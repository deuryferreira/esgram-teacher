//! Motor de corrección de ESGRAM.
//!
//! Crate puro: no depende del sistema operativo. Recibe eventos de teclado ya
//! resueltos a caracteres y devuelve acciones de edición. Ver `docs/ARQUITECTURA.md` §4.
//!
//! Convención: cuando el motor ve un delimitador (espacio, puntuación), ese carácter
//! **ya está escrito** en la aplicación. Por eso la corrección borra la palabra *más* el
//! delimitador y los reescribe.
//!
//! `Enter` es especial: el motor nunca corrige en él (en un chat el mensaje ya se envió y no
//! hay forma segura de editarlo) y olvida lo escrito.
//!
//! Principio rector: ante la duda, no tocar. Si el motor no está seguro de qué hay en pantalla
//! (clic, foco nuevo, texto que no vio), se calla.

mod context;
mod detect;
mod line;
pub mod profile;
#[doc(hidden)]
pub mod sim;

use context::Sentence;
use detect::Detector;
use esgram_dictionary::{Dictionary, Language, Lookup, Names, Resolved, is_apostrophe};
use line::{Line, MAX_REWRITE_CHARS, Origin, Seg};
use profile::PersonalProfile;
use std::sync::Arc;

/// Versión del motor, útil para la UI y los logs.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Evento de entrada ya resuelto a carácter por la capa de plataforma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    /// Carácter escrito (incluye `á`, `ñ`, `¿`...).
    Char(char),
    Backspace,
    /// El buffer deja de ser confiable: clic, flechas, cambio de foco, Ctrl+algo...
    Reset,
    /// Como `Reset`, pero la plataforma sabe que lo que viene empieza en un límite conocido
    /// (campo vacío, inicio de texto): permite abrir `¿` en la primera frase.
    ResetAtStart,
}

/// Comando explícito del usuario (atajos de teclado).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Cambia la última palabra por la siguiente forma válida; al agotarlas vuelve a la escrita.
    CorrectOrCycleLast,
    /// Deshace la última edición del motor, si fue la acción inmediatamente anterior.
    UndoLast,
}

/// Edición que la plataforma debe aplicar sobre la aplicación en primer plano.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditAction {
    /// Borrar `n` caracteres hacia atrás.
    Backspace(usize),
    /// Escribir texto Unicode.
    Insert(String),
    /// Mover el cursor `n` caracteres a la izquierda (autocierre de `¿?`).
    CursorLeft(usize),
    /// Borrar `n` caracteres hacia delante (tecla Supr).
    Delete(usize),
}

/// Qué hacer con los errores de tecleo (S14).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TyposMode {
    /// No se tocan (por defecto).
    #[default]
    Off,
    /// El texto no cambia: el atajo de ciclar ofrece candidatos.
    Suggest,
    /// Como `Suggest`, y además el motor plantea preguntas (corregir un typo dudoso, aprender
    /// una palabra) que la píldora muestra y se responden con los atajos de corregir/deshacer.
    Ask,
    /// Se corrigen solos, con reglas muy estrictas.
    Auto,
}

/// Una pregunta que el motor plantea con `[typos] mode = "ask"` (S21i). Se contesta con los atajos
/// de siempre: el de corregir es «sí» y el de deshacer es «no». Caduca con la siguiente tecla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// «¿Corregir `typed` a `fixed`?» Sí = reescribe la palabra; no = no vuelve a preguntar.
    ConfirmFix { typed: String, fixed: String },
    /// «¿Aprender `word`?» Sí = palabra propia al instante; no = no vuelve a preguntar.
    LearnWord { word: String },
}

/// Palabras que deben pasar entre dos preguntas (se multiplica si el usuario las ignora).
const ASK_COOLDOWN: u32 = 6;

/// Opciones del motor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EngineConfig {
    /// Errores de tecleo (`porqeu` → `porque`).
    pub typos: TyposMode,
    /// Al escribir `¿`/`¡` se inserta el cierre y el cursor queda en medio.
    pub auto_close: bool,
    /// Al escribir `?`/`!` sin apertura, se inserta `¿`/`¡` al inicio de la oración.
    pub retro_open: bool,
}

/// Última edición del motor (para deshacer en S5): lo que había y lo que se escribió.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub before: String,
    pub after: String,
}

/// Cómo se deshace la última edición.
#[derive(Debug, Clone)]
enum UndoKind {
    /// Se reescribió texto: `line` es la línea que queda tras deshacer. `by_backspace`: un
    /// Retroceso inmediato también la deshace.
    Rewrite { line: Line, by_backspace: bool },
    /// Se insertó el cierre `?`/`!` a la derecha del cursor: se borra con Supr.
    AutoClose,
}

#[derive(Debug, Clone)]
struct Undo {
    edit: Edit,
    kind: UndoKind,
}

/// Cierre autoinsertado que sigue a la derecha del cursor.
#[derive(Debug, Clone, Copy)]
struct Pending {
    closer: char,
    /// Índice, en la línea, del `¿`/`¡` que lo originó.
    opener_seg: usize,
}

/// Cómo se llegó a una forma corregida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixKind {
    /// Corrección del diccionario al cerrar la palabra.
    Auto,
    /// Corrección por contexto de oración (`¿que` → `¿qué`).
    Context,
    /// Forma elegida con el atajo de ciclar.
    Cycle,
    /// Corrección de un error de tecleo (S14).
    Typo,
}

/// Señal de aprendizaje: solo palabras sueltas, nunca frases (ver `docs/ARQUITECTURA.md` §8).
/// «Aceptada» significa «no deshecha antes de la siguiente tecla o comando».
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    CorrectionKept {
        typed: String,
        fixed: String,
        kind: FixKind,
    },
    CorrectionUndone {
        typed: String,
        fixed: String,
        kind: FixKind,
    },
    UnknownWord {
        word: String,
    },
    /// Respuesta a «¿aprender esta palabra?» (S21i): `accepted` = sí; si no, no volver a preguntar.
    UserWord {
        word: String,
        accepted: bool,
    },
    /// Con la palabra anterior `prev`, el usuario eligió `form` para `typed` (o lo deshizo).
    /// Solo para el conjunto cerrado de palabras de contexto y con vecina frecuente.
    ContextChoice {
        prev: String,
        typed: String,
        form: String,
        undone: bool,
    },
}

/// Tope de señales sin recoger: si nadie las drena, se descartan las más viejas.
const MAX_SIGNALS: usize = 64;

/// Motor de corrección. Mantiene la palabra en curso y la línea de texto reciente.
#[derive(Debug)]
pub struct Engine {
    /// Diccionario del idioma activo; los demás esperan en `others` (ver `set_language`).
    dictionary: Dictionary,
    others: Vec<Dictionary>,
    /// Configuración pedida (sin máscara); `config` es la efectiva para el idioma activo.
    base_config: EngineConfig,
    config: EngineConfig,
    word: String,
    line: Line,
    sentence: Sentence,
    /// Pila de cierres autoinsertados (siempre a la derecha del cursor).
    ahead: Vec<Pending>,
    /// Se descarta con la siguiente tecla o comando: solo hay un nivel de deshacer.
    undo: Option<Undo>,
    /// Palabra deshecha que el usuario retomó: si se cierra igual, no se vuelve a corregir.
    protected: Option<String>,
    /// `false`: no se corrige nada solo (la `Line` sigue la pantalla y los comandos funcionan).
    auto: bool,
    /// Última corrección aún sin resolver (aceptada o deshecha).
    unconfirmed: Option<(String, String, FixKind)>,
    /// Palabra anterior de la corrección sin resolver, si cuenta como contexto (S13).
    unconfirmed_prev: Option<String>,
    /// La palabra en curso es una retomada con Retroceso (ya se contó como desconocida).
    resumed: bool,
    signals: Vec<(Language, Signal)>,
    /// Lo aprendido del usuario (vacío por defecto): excepciones, palabras propias, orden.
    profile: Arc<PersonalProfile>,
    /// Nombres del usuario (`nombres.txt`): mandan sobre todo lo demás.
    user_names: Arc<Names>,
    /// Perfiles y nombres de los idiomas que no están activos.
    stash_profiles: Vec<(Language, Arc<PersonalProfile>)>,
    stash_names: Vec<(Language, Arc<Names>)>,
    /// Detección del idioma por oración (S18c): opt-in y solo con dos idiomas cargados.
    detect: bool,
    detector: Detector,
    /// Idioma con el que se hizo la corrección sin resolver (puede haber cambiado desde entonces).
    unconfirmed_lang: Language,
    /// Pregunta abierta (S21i) y cuántas se plantearon (el reloj de la píldora).
    question: Option<Question>,
    question_seq: u64,
    /// Palabras cerradas desde la última pregunta y preguntas seguidas sin contestar.
    words_since_ask: u32,
    ignored_asks: u32,
    /// Palabras desconocidas vistas en esta sesión (para preguntar a la segunda vez).
    seen_unknown: std::collections::HashMap<String, u8>,
    /// Respuestas de esta sesión: palabras aprendidas y palabras por las que no preguntar.
    session_known: std::collections::HashSet<String>,
    session_blocked: std::collections::HashSet<String>,
}

/// `¿¡` solo vale en es-419. Los errores de tecleo valen en los dos idiomas (en inglés, solo los
/// de teclado: sin reglas de ortografía del español ni lista de pegadas).
fn effective_config(mut config: EngineConfig, language: Language) -> EngineConfig {
    if language != Language::Es419 {
        config.auto_close = false;
        config.retro_open = false;
    }
    config
}

fn stash_put<T>(stash: &mut Vec<(Language, T)>, language: Language, value: T) {
    stash.retain(|(l, _)| *l != language);
    stash.push((language, value));
}

fn stash_take<T: Default>(stash: &mut Vec<(Language, T)>, language: Language) -> T {
    match stash.iter().position(|(l, _)| *l == language) {
        Some(i) => stash.swap_remove(i).1,
        None => T::default(),
    }
}

impl Engine {
    pub fn new(dictionary: Dictionary) -> Self {
        Self::with_config(dictionary, EngineConfig::default())
    }

    pub fn with_config(dictionary: Dictionary, config: EngineConfig) -> Self {
        Self {
            config: effective_config(config, dictionary.language()),
            base_config: config,
            dictionary,
            others: Vec::new(),
            word: String::new(),
            line: Line::default(),
            sentence: Sentence::default(),
            ahead: Vec::new(),
            undo: None,
            protected: None,
            auto: true,
            unconfirmed: None,
            unconfirmed_prev: None,
            resumed: false,
            signals: Vec::new(),
            profile: Arc::default(),
            user_names: Arc::default(),
            stash_profiles: Vec::new(),
            stash_names: Vec::new(),
            detect: false,
            detector: Detector::default(),
            unconfirmed_lang: Language::Es419,
            question: None,
            question_seq: 0,
            words_since_ask: ASK_COOLDOWN,
            ignored_asks: 0,
            seen_unknown: std::collections::HashMap::new(),
            session_known: std::collections::HashSet::new(),
            session_blocked: std::collections::HashSet::new(),
        }
    }

    /// Decide qué preguntar de una palabra desconocida: un typo con candidato claro, o (a la
    /// segunda vez que aparece en la sesión) si es una palabra propia.
    fn maybe_ask(&mut self, typed: &str) {
        let key = typed.to_lowercase();
        let seen = {
            let n = self.seen_unknown.entry(key.clone()).or_insert(0);
            *n = n.saturating_add(1);
            *n
        };
        if self.seen_unknown.len() > 256 {
            self.seen_unknown.clear();
        }
        if let Some(fixed) = self
            .dictionary
            .typo_suggestions_quick(typed)
            .into_iter()
            .next()
        {
            if !self.profile.is_exception(typed, &fixed) {
                self.post_question(Question::ConfirmFix {
                    typed: typed.to_string(),
                    fixed,
                });
            }
        } else if seen == 2 && typed.chars().count() >= 4 && typed.chars().all(char::is_alphabetic)
        {
            self.post_question(Question::LearnWord {
                word: typed.to_string(),
            });
        }
    }

    /// La pregunta abierta, si la hay.
    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref()
    }

    /// Cuántas preguntas se han planteado: cambia cada vez que aparece una nueva.
    pub fn question_seq(&self) -> u64 {
        self.question_seq
    }

    fn ask_allowed(&self, word: &str) -> bool {
        let wait = ASK_COOLDOWN << self.ignored_asks.min(4);
        let key = word.to_lowercase();
        self.config.typos == TyposMode::Ask
            && self.auto
            && self.words_since_ask >= wait
            && !self.profile.ask_blocked(word)
            && !self.session_blocked.contains(&key)
    }

    fn post_question(&mut self, q: Question) {
        self.question = Some(q);
        self.question_seq += 1;
        self.words_since_ask = 0;
    }

    /// Contesta la pregunta abierta con el atajo de corregir (`yes`) o el de deshacer.
    fn answer(&mut self, q: Question, yes: bool) -> Vec<EditAction> {
        self.ignored_asks = 0;
        match q {
            Question::ConfirmFix { typed, .. } if yes => {
                let _ = typed;
                self.cycle_last()
            }
            Question::ConfirmFix { typed, .. } => {
                self.session_blocked.insert(typed.to_lowercase());
                self.emit(Signal::UserWord {
                    word: typed,
                    accepted: false,
                });
                Vec::new()
            }
            Question::LearnWord { word } => {
                if yes {
                    self.session_known.insert(word.to_lowercase());
                } else {
                    self.session_blocked.insert(word.to_lowercase());
                }
                self.emit(Signal::UserWord {
                    word,
                    accepted: yes,
                });
                Vec::new()
            }
        }
    }

    /// Idioma activo.
    pub fn language(&self) -> Language {
        self.dictionary.language()
    }

    /// Añade el diccionario de otro idioma (o sustituye el ya cargado de ese idioma) sin
    /// activarlo. Si es el del idioma activo, se cambia en caliente sin tocar el estado de escritura.
    pub fn add_dictionary(&mut self, dictionary: Dictionary) {
        let language = dictionary.language();
        if language == self.dictionary.language() {
            self.dictionary = dictionary;
        } else {
            self.others.retain(|d| d.language() != language);
            self.others.push(dictionary);
        }
    }

    /// ¿Hay un diccionario cargado para este idioma (activo o no)?
    pub fn has_language(&self, language: Language) -> bool {
        language == self.dictionary.language()
            || self.others.iter().any(|d| d.language() == language)
    }

    /// Cambia el idioma activo. `false` (y nada cambia) si ese idioma no está cargado. La
    /// corrección pendiente se resuelve con el idioma antiguo y se olvida lo escrito en curso.
    pub fn set_language(&mut self, language: Language) -> bool {
        let current = self.dictionary.language();
        if language == current {
            return true;
        }
        let Some(pos) = self.others.iter().position(|d| d.language() == language) else {
            return false;
        };
        self.resolve(false);
        self.forget(false);
        self.undo = None;
        self.unconfirmed_prev = None;
        self.detector.end_sentence();
        self.activate(pos, current, language);
        true
    }

    /// Cambia el diccionario, el perfil, los nombres y la configuración efectiva al idioma `language`
    /// (en `others[pos]`). No toca el estado de escritura.
    fn activate(&mut self, pos: usize, current: Language, language: Language) {
        let next = self.others.swap_remove(pos);
        let old = std::mem::replace(&mut self.dictionary, next);
        self.others.push(old);
        let profile = stash_take(&mut self.stash_profiles, language);
        let names = stash_take(&mut self.stash_names, language);
        let old_profile = std::mem::replace(&mut self.profile, profile);
        let old_names = std::mem::replace(&mut self.user_names, names);
        stash_put(&mut self.stash_profiles, current, old_profile);
        stash_put(&mut self.stash_names, current, old_names);
        self.config = effective_config(self.base_config, language);
    }

    /// Activa o desactiva la detección del idioma por oración (S18c). Solo actúa con los dos
    /// idiomas cargados. Es pegajosa: no vuelve sola al idioma de la aplicación hasta que se
    /// cambie de aplicación o de configuración (`set_language`).
    pub fn set_detect(&mut self, on: bool) {
        self.detect = on;
        self.detector.end_sentence();
    }

    fn detecting(&self) -> bool {
        self.detect && !self.others.is_empty()
    }

    /// Veto de la detección: la oración es del otro idioma (o lo parece), así que no se abre `¿`,
    /// ni se corrigen typos ni se aplica contexto aprendido.
    fn vetoed(&self) -> bool {
        self.detecting() && self.detector.contradicts(self.dictionary.language())
    }

    /// Cambio decidido por la detección: no olvida lo escrito (la `Line` y la oración hacen falta
    /// para deshacer y para `¿`), y la corrección pendiente conserva su idioma.
    fn switch_detected(&mut self, language: Language) {
        let current = self.dictionary.language();
        if language == current {
            return;
        }
        if let Some(pos) = self.others.iter().position(|d| d.language() == language) {
            self.activate(pos, current, language);
        }
    }

    /// Sustituye el perfil personal de un idioma (el activo o uno en espera).
    pub fn set_profile_for(&mut self, language: Language, profile: Arc<PersonalProfile>) {
        if language == self.dictionary.language() {
            self.profile = profile;
        } else {
            stash_put(&mut self.stash_profiles, language, profile);
        }
    }

    /// Sustituye los nombres del usuario de un idioma (solo es-419 los usa hoy).
    pub fn set_user_names_for(&mut self, language: Language, names: Arc<Names>) {
        if language == self.dictionary.language() {
            self.user_names = names;
        } else {
            stash_put(&mut self.stash_names, language, names);
        }
    }

    /// Sustituye los nombres del usuario (`nombres.txt`). Solo cambia el puntero.
    pub fn set_user_names(&mut self, names: Arc<Names>) {
        let language = self.dictionary.language();
        self.set_user_names_for(language, names);
    }

    /// Sustituye el perfil personal. Solo cambia el puntero: no toca el estado de escritura.
    pub fn set_profile(&mut self, profile: Arc<PersonalProfile>) {
        let language = self.dictionary.language();
        self.set_profile_for(language, profile);
    }

    /// Recoge (y vacía) las señales de aprendizaje acumuladas.
    pub fn drain_signals(&mut self) -> Vec<Signal> {
        std::mem::take(&mut self.signals)
            .into_iter()
            .map(|(_, s)| s)
            .collect()
    }

    /// Como [`Engine::drain_signals`], con el idioma en que se emitió cada señal
    /// (cada idioma aprende en su propia base).
    pub fn drain_signals_tagged(&mut self) -> Vec<(Language, Signal)> {
        std::mem::take(&mut self.signals)
    }

    fn emit(&mut self, signal: Signal) {
        let language = self.dictionary.language();
        self.emit_as(language, signal);
    }

    fn emit_as(&mut self, language: Language, signal: Signal) {
        if self.signals.len() >= MAX_SIGNALS {
            self.signals.remove(0);
        }
        self.signals.push((language, signal));
    }

    /// Palabra anterior (en minúsculas) si `segs[at]` va justo tras «palabra + un espacio» y
    /// esa palabra es frecuente del léxico: solo así sirve de contexto (y se puede guardar).
    fn context_before(&self, at: usize) -> Option<String> {
        const MAX_PREV_RANK: u16 = 3000;
        if at < 2 {
            return None;
        }
        let (Seg::Word { shown, .. }, Seg::Punct(' ')) =
            (self.line.segs.get(at - 2)?, self.line.segs.get(at - 1)?)
        else {
            return None;
        };
        let prev = shown.to_lowercase();
        self.dictionary
            .rank(&prev)
            .is_some_and(|r| r <= MAX_PREV_RANK)
            .then_some(prev)
    }

    /// ¿Esta palabra desconocida puede tratarse como typo? Fuera: nombres, palabras del usuario,
    /// URLs, correos y rutas (un `.` `/` `:` `@` pegado), y mayúsculas a mitad de línea.
    fn typo_candidate_ok(&self, typed: &str, delimiter: char) -> bool {
        const GLUE: [char; 6] = ['.', '/', ':', '@', '\\', '_'];
        if self.profile.knows(typed) || self.dictionary.is_name(typed) {
            return false;
        }
        if GLUE.contains(&delimiter) {
            return false;
        }
        if matches!(self.line.segs.last(), Some(Seg::Punct(c)) if GLUE.contains(c)) {
            return false;
        }
        let capitalized = typed.chars().next().is_some_and(char::is_uppercase);
        !capitalized || self.line.segs.is_empty()
    }

    /// Resuelve la corrección pendiente: deshecha (`undone`) o aceptada.
    fn resolve(&mut self, undone: bool) {
        let prev = self.unconfirmed_prev.take();
        let Some((typed, fixed, kind)) = self.unconfirmed.take() else {
            return;
        };
        let lang = self.unconfirmed_lang;
        if let Some(prev) = prev {
            self.emit_as(
                lang,
                Signal::ContextChoice {
                    prev,
                    typed: typed.clone(),
                    form: fixed.clone(),
                    undone,
                },
            );
        }
        self.emit_as(
            lang,
            if undone {
                Signal::CorrectionUndone { typed, fixed, kind }
            } else {
                Signal::CorrectionKept { typed, fixed, kind }
            },
        );
    }

    /// Activa o desactiva la autocorrección. Los comandos explícitos siguen funcionando.
    pub fn set_auto(&mut self, on: bool) {
        self.resolve(false);
        self.auto = on;
        self.ahead.clear();
        self.undo = None;
    }

    /// Cambia las opciones. Los cierres pendientes se olvidan.
    pub fn set_config(&mut self, config: EngineConfig) {
        self.resolve(false);
        self.base_config = config;
        self.config = effective_config(config, self.dictionary.language());
        self.ahead.clear();
        self.undo = None;
    }

    /// Última edición que hizo el motor, hasta que llegue otra tecla.
    pub fn last_edit(&self) -> Option<&Edit> {
        self.undo.as_ref().map(|u| &u.edit)
    }

    /// Procesa un evento y devuelve las ediciones a aplicar (vacío = nada que hacer).
    pub fn on_event(&mut self, event: InputEvent) -> Vec<EditAction> {
        if self.question.take().is_some() {
            self.ignored_asks += 1; // caducó sin respuesta
        }
        let undo = self.undo.take();
        let undone = matches!(event, InputEvent::Backspace)
            && matches!(
                undo,
                Some(Undo {
                    kind: UndoKind::Rewrite {
                        by_backspace: true,
                        ..
                    },
                    ..
                })
            );
        self.resolve(undone);
        match event {
            InputEvent::Reset => self.forget(false),
            InputEvent::ResetAtStart => self.forget(true),
            InputEvent::Backspace => match undo {
                Some(
                    u @ Undo {
                        kind:
                            UndoKind::Rewrite {
                                by_backspace: true, ..
                            },
                        ..
                    },
                ) => self.undo_by_backspace(u),
                _ => self.backspace(),
            },
            InputEvent::Char(c) if self.is_word_char(c) => {
                if self.word.is_empty() {
                    self.resume_adjacent_word();
                }
                self.word.push(c);
                Vec::new()
            }
            InputEvent::Char(delimiter) => self.finish_word(delimiter),
        }
    }

    /// Ejecuta un comando de usuario y devuelve las ediciones a aplicar.
    pub fn on_command(&mut self, command: Command) -> Vec<EditAction> {
        if let Some(q) = self.question.take() {
            self.undo = None;
            return self.answer(q, matches!(command, Command::CorrectOrCycleLast));
        }
        let undo = self.undo.take();
        match command {
            Command::UndoLast => {
                let undone = matches!(
                    undo,
                    Some(Undo {
                        kind: UndoKind::Rewrite { .. },
                        ..
                    })
                );
                self.resolve(undone);
            }
            Command::CorrectOrCycleLast => match self.unconfirmed.take() {
                // El usuario rechazó la forma automática; si era un ciclo, lo sustituye el nuevo.
                Some((typed, fixed, kind)) if kind != FixKind::Cycle => {
                    self.emit(Signal::CorrectionUndone { typed, fixed, kind });
                }
                _ => {}
            },
        }
        match command {
            Command::CorrectOrCycleLast => self.cycle_last(),
            Command::UndoLast => self.undo_last(undo),
        }
    }

    /// Olvida el texto conocido. `reliable`: lo que venga empieza en un límite conocido.
    fn forget(&mut self, reliable: bool) -> Vec<EditAction> {
        self.word.clear();
        self.resumed = false;
        self.protected = None;
        self.line.clear(reliable);
        self.sentence.reset();
        self.ahead.clear();
        Vec::new()
    }

    /// Cierra la palabra en curso por un delimitador y decide si corregirla. Con la detección
    /// activa, la palabra cuenta como evidencia de idioma, pero **se corrige con el idioma que
    /// había**: el cambio vale desde la palabra siguiente.
    fn finish_word(&mut self, delimiter: char) -> Vec<EditAction> {
        let mut decided = None;
        if self.detecting() {
            let current = self.dictionary.language();
            if matches!(delimiter, '\u{bf}' | '\u{a1}') {
                decided = self.detector.inverted_sign(current);
            } else if !self.word.is_empty() {
                decided = self.detector.observe(&self.word, current);
            }
        }
        let end_of_sentence = matches!(delimiter, '.' | '!' | '?' | '\n' | '\r');
        let actions = self.finish_word_in(delimiter);
        if end_of_sentence {
            self.detector.end_sentence();
        }
        if let Some(language) = decided {
            self.switch_detected(language);
        }
        actions
    }

    fn finish_word_in(&mut self, delimiter: char) -> Vec<EditAction> {
        if matches!(delimiter, '\n' | '\r') {
            return self.forget(true);
        }
        let typed = std::mem::take(&mut self.word);
        if typed.is_empty() {
            return self.bare_delimiter(delimiter);
        }

        // Una palabra deshecha y retomada tal cual no se vuelve a corregir.
        let protected = self.protected.take().is_some_and(|p| p == typed);
        let resumed = std::mem::take(&mut self.resumed);

        // El contexto de oración (`¿que`) manda sobre el diccionario.
        let mut unknown = false;
        let mut explicit = false; // corrección pedida por el usuario en `nombres.txt`: sin señales
        let fixed = match self.sentence.fix_word(&typed, delimiter) {
            Some(fixed) => Some((fixed, Origin::Context)),
            None => match self.user_names.resolve_user(&typed) {
                Some(Resolved::Keep) => None,
                Some(Resolved::Fix(fixed)) => {
                    explicit = true;
                    Some((fixed, Origin::Auto))
                }
                // `i.e.` y siglas de una letra: en inglés `i.` no es el pronombre.
                None if delimiter == '.'
                    && typed.chars().count() == 1
                    && self.dictionary.language() == Language::EnUs =>
                {
                    None
                }
                // `dogs'` o una comilla pegada a la palabra: ante la duda, nada.
                None if typed.chars().last().is_some_and(is_apostrophe) => None,
                None => match self.dictionary.lookup(&typed) {
                    Lookup::Unambiguous(fixed) => Some((fixed, Origin::Auto)),
                    Lookup::Unknown => {
                        unknown = true;
                        None
                    }
                    Lookup::Ambiguous | Lookup::Correct => None,
                },
            },
        };
        // Lo aprendido: una palabra que el usuario escribe a menudo no es «desconocida», y una
        // corrección que rechazó varias veces ya no se aplica sola.
        if unknown
            && (self.profile.knows(&typed)
                || self.dictionary.is_name(&typed)
                || self.session_known.contains(&typed.to_lowercase()))
        {
            unknown = false;
        }
        self.words_since_ask = self.words_since_ask.saturating_add(1);
        let fixed = fixed.filter(|(f, _)| explicit || !self.profile.is_exception(&typed, f));
        // Errores de tecleo (S14, opt-in): solo palabras desconocidas, sueltas y en minúscula.
        let mut typo = false;
        let fixed = match fixed {
            // Dos palabras pegadas (`aveces`): también si lo pegado existe en el léxico.
            None if self.config.typos == TyposMode::Auto
                && !self.vetoed()
                && !explicit
                && !protected
                && !resumed
                && self.auto
                && !self.profile.knows(&typed)
                && self.typo_candidate_ok(&typed, delimiter)
                && self.dictionary.glued_fix(&typed).is_some() =>
            {
                typo = true;
                unknown = false;
                self.dictionary
                    .glued_fix(&typed)
                    .filter(|f| !self.profile.is_exception(&typed, f))
                    .map(|f| (f, Origin::Auto))
            }
            // Un typo que el usuario siempre acepta se corrige aunque el modo sea «suggest».
            None if unknown
                && self.config.typos != TyposMode::Off
                && !self.vetoed()
                && !explicit
                && !protected
                && !resumed
                && self.auto
                && self.typo_candidate_ok(&typed, delimiter)
                && self.profile.typo_fix(&typed).is_some() =>
            {
                let learned = self.profile.typo_fix(&typed).map(|f| case_like(&typed, f));
                match learned {
                    Some(f) if f != typed && !self.profile.is_exception(&typed, &f) => {
                        typo = true;
                        unknown = false;
                        Some((f, Origin::Auto))
                    }
                    _ => None,
                }
            }
            None if unknown
                && self.config.typos == TyposMode::Auto
                && !self.vetoed()
                && !explicit
                && !protected
                && !resumed
                && self.auto
                && self.typo_candidate_ok(&typed, delimiter) =>
            {
                let extra = self.profile.typo_margin_steps() as f32 * 0.5;
                match self.dictionary.typo_fix_with(&typed, extra) {
                    Some(f) if !self.profile.is_exception(&typed, &f) => {
                        typo = true;
                        unknown = false; // no es una palabra propia: es un error
                        Some((f, Origin::Auto))
                    }
                    _ => None,
                }
            }
            other => other,
        };
        // Tilde diacrítica con reglas fijas (S22): `nada mas` → `nada más`, `para el,` → `para él,`.
        let fixed = match fixed {
            None if !unknown
                && !self.vetoed()
                && self.dictionary.language() == Language::Es419
                && !explicit =>
            {
                let prev = self.context_before(self.line.segs.len());
                context::diacritic_fix(prev.as_deref(), &typed, delimiter)
                    .map(|f| case_like(&typed, f))
                    .filter(|f| !self.profile.is_exception(&typed, f))
                    .map(|f| (f, Origin::Context))
            }
            other => other,
        };
        // Contexto aprendido (S13): `todo esta` → `todo está`, solo con confianza alta.
        let mut ctx_prev = None;
        let fixed = match fixed {
            None if !unknown && !self.vetoed() && self.dictionary.is_context_word(&typed) => self
                .context_before(self.line.segs.len())
                .and_then(|prev| {
                    let form = self.profile.context_fix(&prev, &typed)?;
                    let form = case_like(&typed, form);
                    (!self.profile.is_exception(&typed, &form)).then_some((prev, form))
                })
                .map(|(prev, form)| {
                    ctx_prev = Some(prev);
                    (form, Origin::Context)
                }),
            other => other,
        };
        if unknown && !protected && !resumed {
            self.emit(Signal::UnknownWord {
                word: typed.clone(),
            });
        }
        let fixed = if protected || !self.auto { None } else { fixed };
        if fixed.is_none()
            && unknown
            && !protected
            && !resumed
            && !self.vetoed()
            && self.config.typos == TyposMode::Ask
            && self.typo_candidate_ok(&typed, delimiter)
            && self.ask_allowed(&typed)
        {
            self.maybe_ask(&typed);
        }

        let skips_closer = self.takes_closer(delimiter);
        if !skips_closer
            && !protected
            && self.auto
            && let Some(actions) = self.try_retro_open(&typed, fixed.as_ref(), delimiter)
        {
            return actions;
        }

        self.sentence.on_delimiter(delimiter);
        let mut edit = None;
        let mut signal = None;
        let (shown, origin, mut actions) = match fixed {
            Some((fixed, origin)) => {
                let kind = if typo {
                    FixKind::Typo
                } else if origin == Origin::Context {
                    FixKind::Context
                } else {
                    FixKind::Auto
                };
                if !explicit {
                    signal = Some((typed.clone(), fixed.clone(), kind));
                }
                let to_delete = typed.chars().count() + 1; // palabra + delimitador
                let actions = vec![
                    EditAction::Backspace(to_delete),
                    EditAction::Insert(format!("{fixed}{delimiter}")),
                ];
                edit = Some(Edit {
                    before: format!("{typed}{delimiter}"),
                    after: format!("{fixed}{delimiter}"),
                });
                (fixed, origin, actions)
            }
            None => {
                let origin = if protected {
                    Origin::Undone
                } else {
                    Origin::Typed
                };
                (typed.clone(), origin, Vec::new())
            }
        };
        if skips_closer {
            // El `?` autoinsertado sigue a la derecha del cursor: se borra en vez de duplicarlo.
            self.ahead.pop();
            actions.push(EditAction::Delete(1));
        }
        self.line.push_word(typed, shown, origin);
        self.line.push_punct(delimiter);
        if let Some(edit) = edit {
            self.undo = Some(Undo {
                edit,
                kind: UndoKind::Rewrite {
                    line: self.line_with_last_word_undone(),
                    by_backspace: true,
                },
            });
            self.unconfirmed_prev = if signal.is_some() { ctx_prev } else { None };
            self.unconfirmed = signal;
            self.unconfirmed_lang = self.dictionary.language();
        }
        self.drop_stale_closers();
        actions
    }

    /// Copia de la línea con la última palabra tal como la escribió el usuario (para deshacer).
    fn line_with_last_word_undone(&self) -> Line {
        let mut line = self.line.clone();
        if let Some(i) = line.last_word_index()
            && let Seg::Word { typed, .. } = line.segs[i].clone()
        {
            line.segs[i] = Seg::Word {
                shown: typed.clone(),
                typed,
                origin: Origin::Undone,
            };
        }
        line
    }

    /// Deshace la última edición con el comando explícito.
    fn undo_last(&mut self, undo: Option<Undo>) -> Vec<EditAction> {
        let Some(Undo { edit, kind }) = undo else {
            return Vec::new();
        };
        match kind {
            UndoKind::Rewrite { line, .. } => {
                self.word.clear();
                self.protected = None;
                self.line = line;
                if !self.ahead.is_empty() {
                    self.ahead.clear();
                }
                vec![
                    EditAction::Backspace(edit.after.chars().count()),
                    EditAction::Insert(edit.before),
                ]
            }
            UndoKind::AutoClose => {
                let at = self.line.segs.len().wrapping_sub(1);
                if self.ahead.last().is_some_and(|p| p.opener_seg == at) {
                    self.ahead.pop();
                    vec![EditAction::Delete(1)]
                } else {
                    Vec::new()
                }
            }
        }
    }

    /// Retroceso justo tras una corrección: el Retroceso del usuario ya se llevó el delimitador,
    /// así que se restaura lo escrito *sin* él y el cursor queda pegado a la palabra.
    fn undo_by_backspace(&mut self, undo: Undo) -> Vec<EditAction> {
        let Undo {
            edit,
            kind: UndoKind::Rewrite { line, .. },
        } = undo
        else {
            return self.backspace();
        };
        let (Some(b), Some(a)) = (edit.before.chars().last(), edit.after.chars().last()) else {
            return self.forget(false);
        };
        self.word.clear();
        self.protected = None;
        self.line = line;
        if b != a || self.line.pop_punct() != Some(b) {
            return self.forget(false);
        }
        if matches!(b, '¿' | '¡') {
            self.sentence.reset();
        }
        let before: String = {
            let mut c = edit.before.chars();
            c.next_back();
            c.collect()
        };
        vec![
            EditAction::Backspace(edit.after.chars().count() - 1),
            EditAction::Insert(before),
        ]
    }

    /// Delimitador sin palabra delante (`", "`, `¿`, `?` tras otro signo...).
    fn bare_delimiter(&mut self, delimiter: char) -> Vec<EditAction> {
        let mut actions = Vec::new();
        // No se autocierra si se sabe que justo antes hay una letra (`hola¿`: no es una pregunta
        // que se abre). Si no se sabe qué hay antes (tras un clic o una flecha, con texto ya
        // escrito en la línea), sí: quien escribe `¿` casi siempre abre una pregunta.
        let prev_is_known_non_letter = !matches!(self.line.segs.last(), Some(Seg::Word { .. }));
        let closer = match delimiter {
            '¿' => Some('?'),
            '¡' => Some('!'),
            _ => None,
        };

        if self.takes_closer(delimiter) {
            self.ahead.pop();
            actions.push(EditAction::Delete(1));
        }
        self.sentence.on_delimiter(delimiter);
        self.line.push_punct(delimiter);

        if let Some(closer) = closer
            && self.config.auto_close
            && self.auto
            && prev_is_known_non_letter
        {
            self.ahead.push(Pending {
                closer,
                opener_seg: self.line.segs.len() - 1,
            });
            actions.push(EditAction::Insert(closer.to_string()));
            actions.push(EditAction::CursorLeft(1));
            self.undo = Some(Undo {
                edit: Edit {
                    before: String::new(),
                    after: closer.to_string(),
                },
                kind: UndoKind::AutoClose,
            });
        }
        self.drop_stale_closers();
        actions
    }

    /// ¿El carácter escrito coincide con el cierre autoinsertado que está a la derecha?
    fn takes_closer(&self, typed: char) -> bool {
        self.ahead.last().is_some_and(|p| p.closer == typed)
    }

    /// Si la línea descartó segmentos antiguos, los índices guardados ya no valen.
    fn drop_stale_closers(&mut self) {
        if self.line.truncated {
            self.ahead.clear();
        }
    }

    /// Retroceso: edita la palabra en curso o, si no la hay, el último segmento de la línea.
    fn backspace(&mut self) -> Vec<EditAction> {
        if !self.word.is_empty() {
            self.word.pop();
            if self.word.is_empty() {
                self.protected = None;
            }
            return Vec::new();
        }
        match self.line.segs.last() {
            Some(Seg::Punct(_)) => {
                let index = self.line.segs.len() - 1;
                let removed = self.line.pop_punct();
                let mut actions = Vec::new();
                if matches!(removed, Some('¿' | '¡')) {
                    self.sentence.reset();
                    // Se borró el signo de apertura: su cierre autoinsertado ya sobra.
                    if self.ahead.last().is_some_and(|p| p.opener_seg == index) {
                        self.ahead.pop();
                        actions.push(EditAction::Delete(1));
                    }
                }
                // Sin más cola, el cursor queda pegado a la palabra: se vuelve a editar.
                if matches!(self.line.segs.last(), Some(Seg::Word { .. })) {
                    self.resume_adjacent_word();
                }
                actions
            }
            Some(Seg::Word { .. }) => {
                // Cursor pegado a una palabra (p. ej. tras ciclarla en curso): se come una letra.
                self.resume_adjacent_word();
                self.word.pop();
                if self.word.is_empty() {
                    self.protected = None;
                }
                Vec::new()
            }
            None => {
                // Se borra algo que el motor no vio: quizá era el `¿`.
                self.line.reliable_start = false;
                self.sentence.reset();
                self.ahead.clear();
                Vec::new()
            }
        }
    }

    /// Si el cursor está pegado a la última palabra, vuelve a editarla como palabra en curso:
    /// así `casa` + Retroceso + `s` da `casas`.
    fn resume_adjacent_word(&mut self) {
        let undone = matches!(
            self.line.segs.last(),
            Some(Seg::Word {
                origin: Origin::Undone,
                ..
            })
        );
        if let Some(shown) = self.line.take_trailing_word() {
            if undone {
                self.protected = Some(shown.clone());
            }
            self.word = shown;
            self.resumed = true;
        }
    }

    /// Cambia la última palabra por la siguiente forma del ciclo.
    fn cycle_last(&mut self) -> Vec<EditAction> {
        // Palabra aún en curso: se trata como la última, sin cola.
        let in_progress = !self.word.is_empty();
        self.protected = None;
        if in_progress {
            let typed = std::mem::take(&mut self.word);
            self.line.push_word(typed.clone(), typed, Origin::Typed);
        }
        let Some(index) = self.line.last_word_index() else {
            return Vec::new();
        };
        let Seg::Word { typed, shown, .. } = self.line.segs[index].clone() else {
            return Vec::new();
        };

        let mut cycle = self.dictionary.cycle_forms(&typed);
        if cycle.is_empty()
            && self.config.typos != TyposMode::Off
            && !self.vetoed()
            && matches!(self.dictionary.lookup(&typed), Lookup::Unknown)
            && !self.dictionary.is_name(&typed)
            && !self.profile.knows(&typed)
        {
            cycle = self.dictionary.typo_suggestions(&typed);
        }
        self.profile.reorder(&typed, &mut cycle);
        let prev = if self.dictionary.is_context_word(&typed) {
            self.context_before(index)
        } else {
            None
        };
        if let Some(prev) = &prev {
            self.profile.reorder_in_context(prev, &typed, &mut cycle);
        }
        cycle.push(typed.clone()); // la escrita siempre cierra el ciclo
        if !cycle.contains(&shown) {
            cycle.insert(0, shown.clone());
        }
        // Sin alternativas (solo lo escrito): nada que hacer.
        if cycle.len() < 2 {
            if in_progress {
                self.resume_adjacent_word();
            }
            return Vec::new();
        }

        let at = cycle.iter().position(|f| *f == shown).unwrap_or(0);
        let next = cycle[(at + 1) % cycle.len()].clone();
        let trailer = self.line.trailer();
        let to_delete = shown.chars().count() + trailer.chars().count();
        let actions = vec![
            EditAction::Backspace(to_delete),
            EditAction::Insert(format!("{next}{trailer}")),
        ];
        let edit = Edit {
            before: format!("{shown}{trailer}"),
            after: format!("{next}{trailer}"),
        };
        let previous = self.line.clone();
        self.unconfirmed_prev = None;
        if next != typed {
            self.unconfirmed = Some((typed.clone(), next.clone(), FixKind::Cycle));
            self.unconfirmed_lang = self.dictionary.language();
            self.unconfirmed_prev = prev;
        }
        self.undo = Some(Undo {
            edit,
            kind: UndoKind::Rewrite {
                line: previous,
                by_backspace: false,
            },
        });
        self.line.segs[index] = Seg::Word {
            typed,
            shown: next,
            origin: Origin::Cycled,
        };
        actions
    }

    /// Apertura retroactiva: al escribir `?`/`!` en una oración sin `¿`/`¡`, la reescribe con el
    /// signo de apertura delante. Solo actúa si todo cuadra (ver `docs/ARQUITECTURA.md` §6);
    /// ante cualquier duda devuelve `None` y no se toca nada.
    fn try_retro_open(
        &mut self,
        typed: &str,
        fixed: Option<&(String, Origin)>,
        delimiter: char,
    ) -> Option<Vec<EditAction>> {
        if !self.config.retro_open
            || self.vetoed()
            || !matches!(delimiter, '?' | '!')
            || self.sentence.opener().is_some()
            || !self.ahead.is_empty()
        {
            return None;
        }
        let segs = &self.line.segs;
        let start = self.line.sentence_start(typed)?;

        // La oración es solo letras, dígitos, espacios y comas: nada de URLs, citas ni código.
        let span = &segs[start..];
        if span.first().is_some_and(|s| !matches!(s, Seg::Word { .. })) {
            return None;
        }
        let plain = span.iter().all(|s| match s {
            Seg::Word { .. } => true,
            Seg::Punct(c) => c.is_ascii_digit() || *c == ' ' || *c == ',',
        });
        if !plain {
            return None;
        }

        // Demasiado larga para reescribirla sin parpadeo ni riesgo.
        let on_screen = self.line.render_from(start).chars().count() + typed.chars().count() + 1;
        if on_screen > MAX_REWRITE_CHARS {
            return None;
        }

        // `jaja?` y `gracias!` no son preguntas: hacen falta ≥ 2 palabras, o un interrogativo suelto.
        let words = span
            .iter()
            .filter(|s| matches!(s, Seg::Word { .. }))
            .count()
            + 1;
        if words < 2 && !(delimiter == '?' && context::is_interrogative(typed)) {
            return None;
        }

        // Con coma, el `¿` va tras la última coma y solo si ahí empieza un interrogativo.
        let mut open_at = start;
        if let Some(comma) = span.iter().rposition(|s| *s == Seg::Punct(',')) {
            if delimiter == '!' {
                return None;
            }
            let after = start + comma + 1;
            let first = (after..segs.len()).find(|&k| segs[k] != Seg::Punct(' '));
            let (opens_with, at) = match first {
                Some(k) => match &segs[k] {
                    Seg::Word { typed, .. } => (typed.as_str(), k),
                    Seg::Punct(_) => return None,
                },
                None => (typed, segs.len()),
            };
            if !context::is_interrogative(opens_with) {
                return None;
            }
            open_at = at;
        }

        // Repaso de la oración con el contexto de S3, como si el `¿` ya hubiera estado.
        let opener = if delimiter == '?' { '¿' } else { '¡' };
        let mut sentence = Sentence::default();
        sentence.on_delimiter(opener);
        let mut rewritten: Vec<Seg> = Vec::new();
        for (k, seg) in segs.iter().enumerate().skip(open_at) {
            match seg {
                Seg::Word { typed, origin, .. } => {
                    let next = match segs.get(k + 1) {
                        Some(Seg::Punct(c)) => *c,
                        _ => delimiter,
                    };
                    // Lo que el usuario eligió con el atajo no se vuelve a tocar.
                    let context_fix = if matches!(origin, Origin::Cycled | Origin::Undone) {
                        None
                    } else {
                        sentence.fix_word(typed, next)
                    };
                    rewritten.push(match context_fix {
                        Some(fixed) => Seg::Word {
                            typed: typed.clone(),
                            shown: fixed,
                            origin: Origin::Context,
                        },
                        None => seg.clone(),
                    });
                }
                Seg::Punct(c) => {
                    sentence.on_delimiter(*c);
                    rewritten.push(seg.clone());
                }
            }
        }
        let (pending_shown, pending_origin) = match sentence.fix_word(typed, delimiter) {
            Some(fixed) => (fixed, Origin::Context),
            None => match fixed {
                Some((fixed, origin)) => (fixed.clone(), *origin),
                None => (typed.to_string(), Origin::Typed),
            },
        };

        let before = format!("{}{typed}{delimiter}", self.line.render_from(open_at));
        let mut text = String::new();
        for seg in &rewritten {
            match seg {
                Seg::Word { shown, .. } => text.push_str(shown),
                Seg::Punct(c) => text.push(*c),
            }
        }
        let after = format!("{opener}{text}{pending_shown}{delimiter}");
        let actions = vec![
            EditAction::Backspace(before.chars().count()),
            EditAction::Insert(after.clone()),
        ];

        let mut previous = self.line.clone();
        previous.push_word(typed.to_string(), typed.to_string(), Origin::Undone);
        previous.push_punct(delimiter);
        self.line.segs.truncate(open_at);
        self.line.push_punct(opener); // el signo recién escrito también forma parte de la línea
        self.line.segs.extend(rewritten);
        self.line
            .push_word(typed.to_string(), pending_shown, pending_origin);
        self.line.push_punct(delimiter);
        self.sentence.on_delimiter(delimiter); // el cierre termina la oración
        self.undo = Some(Undo {
            edit: Edit { before, after },
            kind: UndoKind::Rewrite {
                line: previous,
                by_backspace: true,
            },
        });
        self.drop_stale_closers();
        Some(actions)
    }
}

impl Engine {
    /// ¿Forma parte de una palabra? Letras; en inglés también el apóstrofo tras una letra
    /// (`don't`). El resto delimita.
    fn is_word_char(&self, c: char) -> bool {
        c.is_alphabetic()
            || (is_apostrophe(c)
                && self.dictionary.language() == Language::EnUs
                && self.word.chars().last().is_some_and(char::is_alphabetic))
    }
}

/// `form` con la capitalización de `typed` (`ESTA` → `ESTÁ`, `Esta` → `Está`).
fn case_like(typed: &str, form: &str) -> String {
    let mut letters = typed.chars().filter(|c| c.is_alphabetic());
    let first_upper = letters.next().is_some_and(char::is_uppercase);
    let rest_upper = letters.clone().count() > 0 && letters.all(char::is_uppercase);
    if first_upper && rest_upper {
        form.to_uppercase()
    } else if first_upper {
        let mut c = form.chars();
        c.next()
            .map(|f| f.to_uppercase().chain(c).collect())
            .unwrap_or_default()
    } else {
        form.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use EditAction::{Backspace, Insert};
    use esgram_dictionary::{Form, NO_RANK, Overrides};

    fn engine() -> Engine {
        Engine::new(Dictionary::toy_es())
    }

    /// Diccionario pequeño con frecuencias, para probar el ciclado.
    fn cycling_engine() -> Engine {
        let form = |t: &str, r: u16| Form {
            text: t.into(),
            rank: r,
        };
        let dict = Dictionary::from_entries(vec![
            ("accion".into(), vec![form("acción", 300)]),
            (
                "esta".into(),
                vec![form("está", 20), form("esta", 25), form("ésta", NO_RANK)],
            ),
            (
                "publico".into(),
                vec![
                    form("público", 1089),
                    form("publico", 11931),
                    form("publicó", 13563),
                ],
            ),
        ])
        .unwrap()
        .with_overrides(Overrides::parse("publico\tciclo\tpúblico, publicó, publico\n").unwrap());
        Engine::new(dict)
    }

    const RETRO: EngineConfig = EngineConfig {
        typos: TyposMode::Off,
        auto_close: false,
        retro_open: true,
    };
    const CLOSE: EngineConfig = EngineConfig {
        typos: TyposMode::Off,
        auto_close: true,
        retro_open: false,
    };
    const BOTH: EngineConfig = EngineConfig {
        typos: TyposMode::Off,
        auto_close: true,
        retro_open: true,
    };

    /// Teclea `script` con la configuración dada (motor de juguete) y devuelve la pantalla.
    fn run(config: EngineConfig, script: &str) -> sim::Screen {
        let mut e = Engine::with_config(Dictionary::toy_es(), config);
        sim::run_script(&mut e, script)
    }

    /// Escribe `text` y devuelve las acciones de la última tecla que produjo alguna.
    fn type_str(e: &mut Engine, text: &str) -> Vec<EditAction> {
        let mut last = Vec::new();
        for c in text.chars() {
            let actions = e.on_event(InputEvent::Char(c));
            if !actions.is_empty() {
                last = actions;
            }
        }
        last
    }

    /// Simula la pantalla: teclea `text` y aplica las ediciones del motor.
    fn screen_after(e: &mut Engine, screen: &mut String, text: &str) {
        for c in text.chars() {
            screen.push(c);
            apply(screen, &e.on_event(InputEvent::Char(c)));
        }
    }

    fn apply(screen: &mut String, actions: &[EditAction]) {
        for action in actions {
            match action {
                Backspace(n) => {
                    for _ in 0..*n {
                        screen.pop();
                    }
                }
                Insert(s) => screen.push_str(s),
                other => panic!("este helper no soporta {other:?}; usa sim::Screen"),
            }
        }
    }

    fn cycle(e: &mut Engine, screen: &mut String) -> Vec<EditAction> {
        let actions = e.on_command(Command::CorrectOrCycleLast);
        apply(screen, &actions);
        actions
    }

    #[test]
    fn sin_autocorreccion_no_toca_nada_pero_el_comando_funciona() {
        let mut e = engine();
        e.set_auto(false);
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "la accion ");
        assert_eq!(screen, "la accion ");
        assert!(!cycle(&mut e, &mut screen).is_empty());
        assert_eq!(screen, "la acción ");
        e.set_auto(true);
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "la accion ");
        assert_eq!(screen, "la acción ");
    }

    #[test]
    fn expone_version() {
        assert!(!VERSION.is_empty());
    }

    #[test]
    fn corrige_palabra_univoca_al_cerrar_con_espacio() {
        let mut e = engine();
        assert_eq!(
            type_str(&mut e, "la accion "),
            vec![Backspace(7), Insert("acción ".into())]
        );
    }

    #[test]
    fn corrige_con_puntuacion_como_delimitador() {
        let mut e = engine();
        assert_eq!(
            type_str(&mut e, "camion,"),
            vec![Backspace(7), Insert("camión,".into())]
        );
    }

    #[test]
    fn respeta_mayusculas() {
        let mut e = engine();
        assert_eq!(
            type_str(&mut e, "Accion "),
            vec![Backspace(7), Insert("Acción ".into())]
        );
        assert_eq!(
            type_str(&mut e, "ACCION "),
            vec![Backspace(7), Insert("ACCIÓN ".into())]
        );
    }

    #[test]
    fn no_toca_ambiguas_correctas_ni_desconocidas() {
        let mut e = engine();
        assert!(type_str(&mut e, "esta ").is_empty());
        assert!(type_str(&mut e, "casa ").is_empty());
        assert!(type_str(&mut e, "acción ").is_empty());
        assert!(type_str(&mut e, "zxqwv ").is_empty());
    }

    #[test]
    fn no_corrige_sin_delimitador() {
        let mut e = engine();
        assert!(type_str(&mut e, "accion").is_empty());
    }

    #[test]
    fn retroceso_edita_el_buffer() {
        let mut e = engine();
        // "accioo" → retroceso → "accio" + n → "accion"
        type_str(&mut e, "accioo");
        e.on_event(InputEvent::Backspace);
        e.on_event(InputEvent::Char('n'));
        assert_eq!(
            e.on_event(InputEvent::Char(' ')),
            vec![Backspace(7), Insert("acción ".into())]
        );
    }

    #[test]
    fn reset_descarta_la_palabra_en_curso() {
        let mut e = engine();
        type_str(&mut e, "acc");
        e.on_event(InputEvent::Reset);
        // Tras un clic no sabemos qué hay antes del cursor: solo cuenta lo nuevo.
        assert!(type_str(&mut e, "ion ").is_empty());
    }

    #[test]
    fn varias_palabras_seguidas() {
        let mut e = engine();
        assert_eq!(
            type_str(&mut e, "la informacion "),
            vec![Backspace(12), Insert("información ".into())]
        );
        assert_eq!(
            type_str(&mut e, "del camion "),
            vec![Backspace(7), Insert("camión ".into())]
        );
    }

    #[test]
    fn enter_nunca_corrige_y_olvida() {
        let mut e = engine();
        assert!(type_str(&mut e, "accion\n").is_empty());
        // Tras Enter no hay "última palabra" que ciclar.
        assert!(e.on_command(Command::CorrectOrCycleLast).is_empty());
    }

    // ---- Ciclado (CorrectOrCycleLast) ----

    #[test]
    fn cicla_publico_por_todas_las_formas_y_vuelve() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "publico");
        // Palabra en curso: no hay cola.
        assert_eq!(
            cycle(&mut e, &mut screen),
            vec![Backspace(7), Insert("público".into())]
        );
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "publicó");
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "publico");
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "público");
    }

    #[test]
    fn cicla_la_ultima_palabra_cerrada_con_su_cola() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "el publico, ");
        assert_eq!(screen, "el publico, "); // `publico` es válida: no se autocorrige
        // Cola de 2 caracteres (`, `): se borran y reescriben.
        assert_eq!(
            cycle(&mut e, &mut screen),
            vec![Backspace(9), Insert("público, ".into())]
        );
        assert_eq!(screen, "el público, ");
    }

    #[test]
    fn cicla_una_autocorreccion_hacia_atras_y_adelante() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "accion ");
        assert_eq!(screen, "acción ");
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "accion "); // primer atajo: deshace la autocorrección
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "acción ");
    }

    #[test]
    fn cicla_conservando_mayusculas() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "Esta ");
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "Está ");
    }

    #[test]
    fn palabra_desconocida_o_sin_alternativas_no_hace_nada() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "publi");
        assert!(cycle(&mut e, &mut screen).is_empty());
        screen_after(&mut e, &mut screen, "co"); // la palabra en curso se conserva
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "público");
    }

    #[test]
    fn el_ciclado_expira_con_reset_y_retroceso() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "esta ");
        e.on_event(InputEvent::Reset);
        assert!(e.on_command(Command::CorrectOrCycleLast).is_empty());

        // Retroceso sobre la cola y luego sobre la palabra: ya se está editando, no ciclando.
        screen_after(&mut e, &mut screen, "esta ");
        e.on_event(InputEvent::Backspace); // borra el espacio → vuelve a ser palabra en curso
        e.on_event(InputEvent::Backspace); // borra la `a`
        e.on_event(InputEvent::Backspace);
        e.on_event(InputEvent::Backspace);
        e.on_event(InputEvent::Backspace);
        assert!(e.on_command(Command::CorrectOrCycleLast).is_empty());
    }

    #[test]
    fn escribir_tras_el_ciclado_continua_la_palabra() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "publico");
        cycle(&mut e, &mut screen); // público
        screen_after(&mut e, &mut screen, "s");
        assert_eq!(screen, "públicos");
    }

    #[test]
    fn retroceso_sobre_la_cola_vuelve_a_editar_la_palabra() {
        let mut e = cycling_engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "esta ");
        e.on_event(InputEvent::Backspace); // la app borra el espacio
        screen.pop();
        // Ahora `esta` es de nuevo la palabra en curso: el atajo la cambia sin cola.
        assert_eq!(
            cycle(&mut e, &mut screen),
            vec![Backspace(4), Insert("está".into())]
        );
        assert_eq!(screen, "está");
    }

    // ---- Contexto de oración (¿ ... ?) ----

    /// Teclea `text` en un motor nuevo y devuelve el texto final de la pantalla.
    fn typed(text: &str) -> String {
        let mut e = engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, text);
        screen
    }

    #[test]
    fn pregunta_corrige_el_interrogativo() {
        let mut e = engine();
        assert_eq!(
            type_str(&mut e, "¿que "),
            vec![Backspace(4), Insert("qué ".into())]
        );
        assert_eq!(typed("¿Que?"), "¿Qué?");
        assert_eq!(typed("¿QUIEN es?"), "¿QUIÉN es?");
    }

    #[test]
    fn pregunta_con_enlace_y_por_que() {
        assert_eq!(typed("¿por que no?"), "¿por qué no?");
        assert_eq!(typed("¿de donde vienes?"), "¿de dónde vienes?");
        assert_eq!(typed("¿porque no vienes?"), "¿por qué no vienes?");
    }

    #[test]
    fn pregunta_completa_con_estas() {
        assert_eq!(typed("¿Como estas?"), "¿Cómo estás?");
        assert_eq!(typed("¿donde esta?"), "¿dónde está?");
        // `estas` no cierra la pregunta: no se toca.
        assert_eq!(typed("¿como estas tu?"), "¿cómo estas tú?");
    }

    #[test]
    fn el_diccionario_sigue_corrigiendo_dentro_de_una_pregunta() {
        assert_eq!(typed("¿que accion "), "¿qué acción ");
    }

    #[test]
    fn sin_apertura_o_con_exclamacion_no_se_toca() {
        assert_eq!(typed("que haces? "), "que haces? ");
        assert_eq!(typed("¡que te vaya bien! "), "¡que te vaya bien! ");
        assert_eq!(typed("¿vienes que "), "¿vienes que ");
    }

    #[test]
    fn reset_o_borrar_el_signo_olvida_la_pregunta() {
        let mut e = engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "¿");
        e.on_event(InputEvent::Reset); // un clic: ya no sabemos qué hay antes
        screen_after(&mut e, &mut screen, "que ");
        assert_eq!(screen, "¿que ");

        let mut e = engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "¿");
        e.on_event(InputEvent::Backspace); // se borró el ¿
        screen.pop();
        screen_after(&mut e, &mut screen, "que ");
        assert_eq!(screen, "que ");
    }

    #[test]
    fn el_contexto_se_puede_ciclar_y_deshacer_con_el_atajo() {
        let mut e = engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "¿que ");
        assert_eq!(screen, "¿qué ");
        // La corrección por contexto es una forma más del ciclo: el atajo vuelve a `que`.
        cycle(&mut e, &mut screen);
        assert_eq!(screen, "¿que ");
    }

    // ---- Apertura retroactiva (S4) ----

    fn retro(script: &str) -> String {
        run(RETRO, script).text()
    }

    #[test]
    fn r1_abre_la_pregunta_y_corrige_dentro() {
        assert_eq!(retro("como estas?"), "¿cómo estás?");
        assert_eq!(retro("Como estas?"), "¿Cómo estás?");
        assert_eq!(
            retro("la informacion es correcta?"),
            "¿la información es correcta?"
        );
    }

    #[test]
    fn r1_emite_una_sola_reescritura() {
        let mut e = Engine::with_config(Dictionary::toy_es(), RETRO);
        type_str(&mut e, "como estas");
        assert_eq!(
            e.on_event(InputEvent::Char('?')),
            vec![Backspace(11), Insert("¿cómo estás?".into())]
        );
    }

    #[test]
    fn r2_solo_reescribe_la_oracion_actual() {
        assert_eq!(retro("hola. como estas?"), "hola. ¿cómo estás?");
        assert_eq!(retro("Que? Como estas?"), "¿Qué? ¿Cómo estás?");
        assert_eq!(retro("Si? Como estas?"), "Sí? ¿Cómo estás?");
        assert_eq!(retro("Me voy. Vienes manana?"), "Me voy. ¿Vienes manana?");
    }

    #[test]
    fn r3_con_coma_abre_tras_la_ultima_coma_si_hay_interrogativo() {
        assert_eq!(retro("hola, como estas?"), "hola, ¿cómo estás?");
        assert_eq!(retro("que hiciste ayer, Juan?"), "que hiciste ayer, Juan?");
        assert_eq!(retro("hola, que?"), "hola, ¿qué?");
        assert_eq!(retro("hola, que bueno!"), "hola, que bueno!"); // con `!` y coma, nada
    }

    #[test]
    fn r4_sin_inicio_conocido_no_actua() {
        assert_eq!(retro("{reset}como estas?"), "como estas?");
        assert_eq!(retro("ok{enter}como estas?"), "ok\n¿cómo estás?");
        // La plataforma avisa de que el campo está vacío: la primera frase sí es confiable.
        assert_eq!(retro("{reset}{start}como estas?"), "¿cómo estás?");
    }

    #[test]
    fn r5_falsos_positivos_no_se_tocan() {
        for text in [
            "https://x.com/?a=1",
            "jaja?",
            "jaja... en serio?",
            "10:30 vienes?",
            "dijo \"como estas?",
            "mira (como estas?",
            "mail@x.com como estas?",
            "?",
            "hola??",
            "gracias!",
        ] {
            assert_eq!(retro(text), text, "no debía tocar {text:?}");
        }
        assert_eq!(retro("que?"), "¿qué?"); // un interrogativo suelto sí
    }

    #[test]
    fn r6_respeta_lo_ciclado_y_lo_ya_corregido() {
        let mut e = Engine::with_config(
            {
                let mut c = cycling_engine();
                std::mem::replace(&mut c.dictionary, Dictionary::toy_es())
            },
            RETRO,
        );
        assert_eq!(
            sim::run_script(&mut e, "publico{ciclar} dijo eso?").text(),
            "¿público dijo eso?"
        );
    }

    #[test]
    fn r7_oraciones_con_apertura_o_borradas_a_mano() {
        assert_eq!(retro("¿que haces? y tu?"), "¿qué haces? y tú?");
        assert_eq!(retro("hola. {bs}{bs}, como estas?"), "hola, ¿cómo estás?");
    }

    #[test]
    fn r8_longitud_y_exclamacion() {
        let largo = format!("{}como estas?", "palabra ".repeat(25));
        assert_eq!(retro(&largo), largo);
        assert_eq!(retro("que bueno!"), "¡que bueno!");
        // El `¡` nunca corrige tildes de interrogativos.
        assert_eq!(retro("como estas!"), "¡como estas!");
    }

    #[test]
    fn la_apertura_retroactiva_es_opcional() {
        assert_eq!(
            run(EngineConfig::default(), "como estas?").text(),
            "como estas?"
        );
    }

    #[test]
    fn la_reescritura_se_puede_ciclar_y_deshacer() {
        let mut e = Engine::with_config(Dictionary::toy_es(), RETRO);
        let screen = sim::run_script(&mut e, "como estas?");
        let edit = e.last_edit().unwrap();
        assert_eq!(edit.before, "como estas?");
        assert_eq!(edit.after, "¿cómo estás?");
        assert_eq!(screen.text(), "¿cómo estás?");
    }

    // ---- Autocierre (S4) ----

    fn close(script: &str) -> String {
        run(CLOSE, script).with_cursor()
    }

    #[test]
    fn a1_al_abrir_se_inserta_el_cierre() {
        assert_eq!(close("¿"), "¿|?");
        assert_eq!(close("¡"), "¡|!");
    }

    #[test]
    fn a2_al_cerrar_se_salta_el_autoinsertado() {
        assert_eq!(close("¿como estas?"), "¿cómo estás?|");
        assert_eq!(close("¡que bueno!"), "¡que bueno!|");
        assert_eq!(close("¿hola?"), "¿hola?|");
    }

    #[test]
    fn a3_borrar_el_signo_de_apertura_borra_su_cierre() {
        assert_eq!(close("¿{bs}"), "|");
        assert_eq!(close("¿hola{bs}{bs}{bs}{bs}{bs}"), "|");
        assert_eq!(close("¿ab{bs}"), "¿a|?");
    }

    #[test]
    fn a4_tras_un_clic_con_texto_previo_se_autocierra_y_pegado_a_una_letra_no() {
        // Tras un clic en una línea con texto no se sabe qué hay antes: se cierra igual.
        assert_eq!(close("{reset}¿"), "¿|?");
        assert_eq!(close("{reset}¿como estas?"), "¿cómo estás?|");
        assert_eq!(close("{reset}hola ¿"), "hola ¿|?");
        // Pegado a una letra que sí se escribió: no es una pregunta que se abre.
        assert_eq!(close("hola¿"), "hola¿|");
        assert_eq!(close("{start}¿"), "¿|?");
    }

    #[test]
    fn a5_apertura_anidada() {
        assert_eq!(close("¿¡hola!?"), "¿¡hola!?|");
    }

    #[test]
    fn a6_un_cierre_distinto_no_salta() {
        assert_eq!(close("¿hola!"), "¿hola!|?");
    }

    #[test]
    fn a7_reset_y_enter_pierden_la_pista() {
        assert_eq!(close("¿hola{reset}?"), "¿hola?|?"); // duplicado conocido
        assert_eq!(close("¿hola{enter}"), "¿hola\n|?");
    }

    #[test]
    fn a8_con_ambas_opciones_no_hay_doble_apertura() {
        assert_eq!(run(BOTH, "¿como estas?").with_cursor(), "¿cómo estás?|");
        assert_eq!(run(BOTH, "como estas?").text(), "¿cómo estás?");
    }

    #[test]
    fn el_autocierre_es_opcional() {
        assert_eq!(run(EngineConfig::default(), "¿").with_cursor(), "¿|");
    }

    // ---- Invariante: la línea refleja la pantalla ----

    #[test]
    fn la_linea_mas_la_palabra_coincide_con_la_pantalla() {
        let scripts = [
            "la accion es esta ",
            "hola, que tal, accion{ciclar} ",
            "accion {ciclar}{ciclar}",
            "abc{bs}{bs}x ",
            "uno dos{bs}{bs}{bs}tres cuatro",
            "¿que accion? y mas ",
            "hola. como estas? bien, gracias ",
            "ok{enter}accion camion ",
            "   ",
            "a,b.c;d accion",
            "accion {bs}",
            "accion {bs} camion ",
            "accion {deshacer}x ",
            "¿que {bs}?",
            "como estas?{bs}",
            "como estas?{deshacer} y ",
            "¿{deshacer}hola",
            "accion {bs}{bs}n ",
        ];
        for config in [EngineConfig::default(), RETRO, CLOSE, BOTH] {
            for script in scripts {
                let mut e = Engine::with_config(Dictionary::toy_es(), config);
                let screen = sim::run_script(&mut e, script);
                let known = format!("{}{}", e.line.render(), e.word);
                assert!(
                    screen.before().ends_with(&known),
                    "{config:?} {script:?}: pantalla {:?} vs motor {known:?}",
                    screen.before()
                );
            }
        }
    }

    // ---- Deshacer (S5) ----

    fn cyc(script: &str) -> sim::Screen {
        let mut e = cycling_engine();
        sim::run_script(&mut e, script)
    }

    fn off(script: &str) -> String {
        run(EngineConfig::default(), script).text()
    }

    #[test]
    fn u1_deshacer_restaura_lo_escrito() {
        let mut e = Engine::new(Dictionary::toy_es());
        type_str(&mut e, "accion");
        e.on_event(InputEvent::Char(' '));
        assert!(e.last_edit().is_some());
        assert_eq!(
            e.on_command(Command::UndoLast),
            vec![Backspace(7), Insert("accion ".into())]
        );
        assert!(e.last_edit().is_none());
    }

    #[test]
    fn u2_u3_lo_deshecho_no_se_vuelve_a_corregir() {
        assert_eq!(off("accion {deshacer} camion "), "accion  camión ");
        assert_eq!(off("¿que {deshacer}"), "¿que ");
    }

    #[test]
    fn u4_u5_deshacer_la_apertura_retroactiva() {
        assert_eq!(run(RETRO, "como estas?{deshacer}").text(), "como estas?");
        assert_eq!(
            run(RETRO, "como estas?{deshacer} y?").text(),
            "como estas? y?"
        );
    }

    #[test]
    fn u6_u7_deshacer_el_autocierre() {
        assert_eq!(run(CLOSE, "¿{deshacer}").with_cursor(), "¿|");
        assert_eq!(run(CLOSE, "¿{deshacer}hola?").with_cursor(), "¿hola?|");
        assert_eq!(run(CLOSE, "¿accion?{deshacer}").with_cursor(), "¿accion?|");
    }

    #[test]
    fn u8_deshacer_el_ciclado() {
        assert_eq!(cyc("publico{ciclar}{deshacer}").text(), "publico");
        assert_eq!(
            cyc("publico, {ciclar}{ciclar}{deshacer}").text(),
            "público, "
        );
    }

    #[test]
    fn u9_u10_sin_nada_que_deshacer() {
        assert_eq!(off("{deshacer}"), "");
        assert_eq!(off("hola {deshacer}"), "hola ");
        assert_eq!(off("accion x{deshacer}"), "acción x");
        assert_eq!(off("accion {deshacer}{deshacer}"), "accion ");
    }

    #[test]
    fn u11_el_atajo_puede_volver_a_aplicar_lo_deshecho() {
        assert_eq!(cyc("accion {deshacer}{ciclar}").text(), "acción ");
    }

    #[test]
    fn b1_b2_retroceso_inmediato_deshace_la_correccion() {
        let mut e = Engine::new(Dictionary::toy_es());
        type_str(&mut e, "accion");
        e.on_event(InputEvent::Char(' '));
        assert_eq!(
            e.on_event(InputEvent::Backspace),
            vec![Backspace(6), Insert("accion".into())]
        );
        assert_eq!(off("accion {bs}"), "accion");
        assert_eq!(off("accion {bs} "), "accion ");
    }

    #[test]
    fn b3_b4_la_palabra_retomada_sigue_protegida_solo_si_es_igual() {
        assert_eq!(off("accion {bs}{bs}n "), "accion ");
        assert_eq!(off("accion {bs}{bs}{bs}{bs}{bs}{bs}{bs}camion "), "camión ");
    }

    #[test]
    fn b5_b6_b7_otros_delimitadores_y_contexto() {
        assert_eq!(off("accion,{bs}"), "accion");
        assert_eq!(off("¿que {bs}"), "¿que");
        assert_eq!(off("¿que {bs}?"), "¿que?");
        assert_eq!(run(RETRO, "como estas?{bs}").text(), "como estas");
        assert_eq!(run(BOTH, "como estas?{bs}?").text(), "como estas?");
    }

    #[test]
    fn b8_b9_autocierre_no_cambia() {
        assert_eq!(run(CLOSE, "¿accion?{bs}").with_cursor(), "¿accion|");
        assert_eq!(run(CLOSE, "¿{bs}").with_cursor(), "|");
    }

    #[test]
    fn b10_b11_b12_el_retroceso_normal_sigue_igual() {
        assert_eq!(cyc("publico {ciclar}{bs}").text(), "público");
        assert_eq!(off("accion {bs}{bs}"), "accio");
        assert_eq!(off("accion x{bs}{bs}"), "acción");
    }

    // ---- Señales de aprendizaje (S11) ----

    fn kept(t: &str, f: &str, kind: FixKind) -> Signal {
        Signal::CorrectionKept {
            typed: t.into(),
            fixed: f.into(),
            kind,
        }
    }
    fn undone(t: &str, f: &str, kind: FixKind) -> Signal {
        Signal::CorrectionUndone {
            typed: t.into(),
            fixed: f.into(),
            kind,
        }
    }

    #[test]
    fn correccion_aceptada_con_la_siguiente_tecla() {
        let mut e = engine();
        type_str(&mut e, "camion ");
        assert!(e.drain_signals().is_empty(), "aún sin resolver");
        type_str(&mut e, "x");
        assert_eq!(
            e.drain_signals(),
            vec![kept("camion", "camión", FixKind::Auto)]
        );
        assert!(e.drain_signals().is_empty());
    }

    #[test]
    fn deshacer_con_retroceso_o_comando() {
        let mut e = engine();
        type_str(&mut e, "camion ");
        e.on_event(InputEvent::Backspace);
        assert_eq!(
            e.drain_signals(),
            vec![undone("camion", "camión", FixKind::Auto)]
        );

        let mut e = engine();
        type_str(&mut e, "camion ");
        e.on_command(Command::UndoLast);
        assert_eq!(
            e.drain_signals(),
            vec![undone("camion", "camión", FixKind::Auto)]
        );
    }

    #[test]
    fn reset_cuenta_como_aceptada() {
        let mut e = engine();
        type_str(&mut e, "camion ");
        e.on_event(InputEvent::Reset);
        assert_eq!(
            e.drain_signals(),
            vec![kept("camion", "camión", FixKind::Auto)]
        );
    }

    #[test]
    fn rechazar_la_forma_automatica_con_el_atajo() {
        let mut e = cycling_engine();
        type_str(&mut e, "accion ");
        e.on_command(Command::CorrectOrCycleLast);
        let signals = e.drain_signals();
        assert_eq!(signals[0], undone("accion", "acción", FixKind::Auto));
    }

    #[test]
    fn ciclar_da_una_sola_senal_con_la_forma_final() {
        let mut e = cycling_engine();
        type_str(&mut e, "esta");
        e.on_command(Command::CorrectOrCycleLast);
        e.on_command(Command::CorrectOrCycleLast);
        e.on_command(Command::CorrectOrCycleLast);
        assert!(e.drain_signals().is_empty());
        type_str(&mut e, " ");
        let signals = e.drain_signals();
        let cycles: Vec<_> = signals
            .iter()
            .filter(|s| {
                matches!(
                    s,
                    Signal::CorrectionKept {
                        kind: FixKind::Cycle,
                        ..
                    }
                )
            })
            .collect();
        assert_eq!(cycles.len(), 1, "{signals:?}");
    }

    #[test]
    fn palabra_desconocida_se_cuenta_una_vez() {
        let mut e = engine();
        type_str(&mut e, "zxqwv ");
        assert_eq!(
            e.drain_signals(),
            vec![Signal::UnknownWord {
                word: "zxqwv".into()
            }]
        );
        // Retomarla con Retroceso y cerrarla otra vez no la cuenta de nuevo.
        e.on_event(InputEvent::Backspace);
        type_str(&mut e, " ");
        assert!(e.drain_signals().is_empty());
    }

    #[test]
    fn enter_no_emite_la_palabra_a_medias() {
        let mut e = engine();
        type_str(&mut e, "zxqwv");
        e.on_event(InputEvent::Char('\n'));
        assert!(e.drain_signals().is_empty());
    }

    #[test]
    fn las_senales_solo_llevan_palabras_sueltas() {
        let mut e = engine();
        type_str(&mut e, "la informacion del camion no esta zxqwv, bien. ");
        e.on_event(InputEvent::Reset);
        for s in e.drain_signals() {
            let words: Vec<&str> = match &s {
                Signal::CorrectionKept { typed, fixed, .. }
                | Signal::CorrectionUndone { typed, fixed, .. } => vec![typed, fixed],
                Signal::UnknownWord { word } | Signal::UserWord { word, .. } => vec![word],
                Signal::ContextChoice {
                    prev, typed, form, ..
                } => vec![prev, typed, form],
            };
            for w in words {
                assert!(w.chars().all(char::is_alphabetic), "{w:?}");
            }
        }
    }

    #[test]
    fn la_cola_de_senales_tiene_tope() {
        let mut e = engine();
        for _ in 0..200 {
            type_str(&mut e, "zxqwv ");
        }
        assert_eq!(e.drain_signals().len(), MAX_SIGNALS);
    }

    // ---- Perfil personal (S12) ----
    fn with_profile(
        exceptions: &[(&str, &str)],
        known: &[&str],
        picks: &[(&str, &str, i64)],
    ) -> Engine {
        let mut e = cycling_engine();
        e.set_profile(Arc::new(PersonalProfile::new(
            exceptions
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string())),
            known.iter().map(|w| w.to_string()),
            picks
                .iter()
                .map(|(a, b, n)| (a.to_string(), b.to_string(), *n)),
        )));
        e
    }

    #[test]
    fn una_excepcion_frena_la_autocorreccion_pero_no_el_ciclo() {
        let mut e = with_profile(&[("accion", "acción")], &[], &[]);
        let mut screen = crate::sim::run_script(&mut e, "la accion ");
        assert_eq!(screen.text(), "la accion ");
        // El ciclo con el atajo sigue disponible.
        screen.apply(&e.on_command(Command::CorrectOrCycleLast));
        assert_eq!(screen.text(), "la acción ");
    }

    #[test]
    fn una_excepcion_frena_tambien_las_de_contexto() {
        let mut plain = cycling_engine();
        let base = crate::sim::run_script(&mut plain, "¿que ").text();
        assert_eq!(base, "¿qué ");
        let mut e = with_profile(&[("que", "qué")], &[], &[]);
        assert_eq!(crate::sim::run_script(&mut e, "¿que ").text(), "¿que ");
    }

    #[test]
    fn una_palabra_conocida_no_se_vuelve_a_contar_como_desconocida() {
        let mut e = with_profile(&[], &["zxqwv"], &[]);
        type_str(&mut e, "zxqwv ");
        assert!(e.drain_signals().is_empty());
        let mut e = cycling_engine();
        type_str(&mut e, "zxqwv ");
        assert_eq!(e.drain_signals().len(), 1);
    }

    #[test]
    fn el_orden_personal_cambia_el_primer_paso_del_ciclo() {
        let word = "publico";
        let after = |n: usize, e: &mut Engine| {
            crate::sim::run_script(e, &format!("{word}{}", "{ciclar}".repeat(n))).text()
        };
        let base: Vec<String> = (1..=4).map(|n| after(n, &mut cycling_engine())).collect();
        let target = base
            .iter()
            .find(|t| **t != base[0] && *t != word)
            .expect("el ciclo tiene al menos dos formas distintas de lo escrito")
            .clone();
        let mut e = with_profile(&[], &[], &[(word, &target, 5)]);
        assert_eq!(after(1, &mut e), target);
    }

    #[test]
    fn con_perfil_vacio_nada_cambia() {
        let mut a = cycling_engine();
        let mut b = cycling_engine();
        b.set_profile(Arc::default());
        let script = "la informacion del camion no esta zxqwv, bien. {ciclar}";
        assert_eq!(
            crate::sim::run_script(&mut a, script).text(),
            crate::sim::run_script(&mut b, script).text()
        );
    }

    // ---- Nombres (S12.5) ----
    fn names_engine(user: &str) -> Engine {
        let form = |t: &str, r: u16| Form {
            text: t.into(),
            rank: r,
        };
        let dict = Dictionary::from_entries(vec![
            ("jose".into(), vec![form("José", 4401), form("Jose", 20451)]),
            ("martinez".into(), vec![form("Martínez", 900)]),
        ])
        .unwrap()
        .with_names(Names::parse_curated("efrain\tEfraín\tauto\njose\tJosé\tauto\n").unwrap());
        let mut e = Engine::new(dict);
        e.set_user_names(Arc::new(Names::parse_user(user).unwrap()));
        e
    }

    #[test]
    fn nombre_curado_se_corrige_y_no_es_desconocido() {
        let mut e = names_engine("");
        assert_eq!(
            crate::sim::run_script(&mut e, "hola Jose y Efrain ").text(),
            "hola José y Efraín "
        );
        let signals = e.drain_signals();
        assert!(!signals.iter().any(|s| matches!(
            s,
            Signal::UnknownWord { word } if word == "Efrain" || word == "Jose"
        )));
    }

    #[test]
    fn el_archivo_del_usuario_manda_y_no_deja_senales() {
        // «Jose» sin tilde se respeta aunque la lista curada diga José.
        let mut e = names_engine("Jose\n");
        assert_eq!(
            crate::sim::run_script(&mut e, "hola Jose ").text(),
            "hola Jose "
        );
        // Se aplica aunque se teclee en minúscula, y se puede deshacer.
        let mut e = names_engine("Pérez\nlucía → Lucía\n");
        assert_eq!(
            crate::sim::run_script(&mut e, "perez lucia ").text(),
            "Pérez Lucía "
        );
        assert!(e.drain_signals().is_empty());
        let mut e = names_engine("Pérez\n");
        assert_eq!(
            crate::sim::run_script(&mut e, "perez {deshacer}").text(),
            "perez "
        );
        assert!(e.drain_signals().is_empty());
    }

    #[test]
    fn el_archivo_del_usuario_gana_a_una_excepcion_aprendida() {
        let mut e = names_engine("Martínez\n");
        e.set_profile(Arc::new(PersonalProfile::new(
            [("martinez".to_string(), "martínez".to_string())],
            [],
            [],
        )));
        assert_eq!(
            crate::sim::run_script(&mut e, "martinez ").text(),
            "Martínez "
        );
    }

    // ---- Contexto por bigramas (S13) ----
    /// Diccionario con `esta/está` y una palabra frecuente `todo` (rango bajo).
    fn context_engine(auto: bool) -> Engine {
        let form = |t: &str, r: u16| Form {
            text: t.into(),
            rank: r,
        };
        let dict = Dictionary::from_entries(vec![
            (
                "esta".into(),
                vec![form("está", 20), form("esta", 25), form("estar", 400)],
            ),
            ("la".into(), vec![form("la", 5)]),
            ("todo".into(), vec![form("todo", 30)]),
            ("zzrara".into(), vec![form("zzrara", 9000)]),
        ])
        .unwrap();
        let mut e = Engine::new(dict);
        let order = [(
            "todo".to_string(),
            "esta".to_string(),
            "estar".to_string(),
            4,
        )];
        let autos = if auto {
            vec![("todo".to_string(), "esta".to_string(), "está".to_string())]
        } else {
            vec![]
        };
        e.set_profile(Arc::new(
            PersonalProfile::default().with_context(order, autos),
        ));
        e
    }

    #[test]
    fn el_contexto_cambia_el_orden_del_ciclo_solo_con_esa_vecina() {
        let mut e = context_engine(false);
        assert_eq!(
            crate::sim::run_script(&mut e, "todo esta{ciclar}").text(),
            "todo estar"
        );
        let mut e = context_engine(false);
        assert_eq!(
            crate::sim::run_script(&mut e, "la esta{ciclar}").text(),
            "la está"
        );
    }

    #[test]
    fn el_contexto_autocorrige_solo_con_confianza_y_vecina_correcta() {
        let mut e = context_engine(true);
        assert_eq!(
            crate::sim::run_script(&mut e, "todo esta ").text(),
            "todo está "
        );
        let mut e = context_engine(true);
        assert_eq!(
            crate::sim::run_script(&mut e, "la esta ").text(),
            "la esta "
        );
        // Coma entre las dos: no hay contexto.
        let mut e = context_engine(true);
        assert_eq!(
            crate::sim::run_script(&mut e, "todo, esta ").text(),
            "todo, esta "
        );
        // Sin confianza (solo orden): no se autocorrige.
        let mut e = context_engine(false);
        assert_eq!(
            crate::sim::run_script(&mut e, "todo esta ").text(),
            "todo esta "
        );
    }

    #[test]
    fn el_contexto_se_deshace_y_deja_la_senal() {
        let mut e = context_engine(true);
        let screen = crate::sim::run_script(&mut e, "todo esta {deshacer}x");
        assert_eq!(screen.text(), "todo esta x");
        let signals = e.drain_signals();
        assert!(signals.iter().any(|s| matches!(
            s,
            Signal::ContextChoice { prev, typed, form, undone: true }
                if prev == "todo" && typed == "esta" && form == "está"
        )));
    }

    #[test]
    fn ciclar_con_contexto_deja_una_senal_al_confirmar() {
        let mut e = context_engine(false);
        crate::sim::run_script(&mut e, "todo esta{ciclar} ");
        let signals = e.drain_signals();
        assert!(signals.iter().any(|s| matches!(
            s,
            Signal::ContextChoice { prev, form, undone: false, .. }
                if prev == "todo" && form == "estar"
        )));
    }

    #[test]
    fn una_vecina_rara_no_genera_contexto() {
        let mut e = context_engine(false);
        crate::sim::run_script(&mut e, "zzrara esta{ciclar} ");
        assert!(
            e.drain_signals()
                .iter()
                .all(|s| !matches!(s, Signal::ContextChoice { .. }))
        );
    }

    // ---- Errores de tecleo (S14) ----
    fn typo_engine(mode: TyposMode) -> Engine {
        let form = |t: &str, r: u16| Form {
            text: t.into(),
            rank: r,
        };
        let dict = Dictionary::from_entries(vec![
            ("hola".into(), vec![form("hola", 300)]),
            ("porque".into(), vec![form("porque", 50)]),
            ("trabajo".into(), vec![form("trabajo", 400)]),
        ])
        .unwrap();
        Engine::with_config(
            dict,
            EngineConfig {
                typos: mode,
                ..EngineConfig::default()
            },
        )
    }

    #[test]
    fn typos_apagado_no_cambia_nada() {
        let mut e = typo_engine(TyposMode::Off);
        assert_eq!(
            crate::sim::run_script(&mut e, "hoal porqeu ").text(),
            "hoal porqeu "
        );
    }

    #[test]
    fn typos_auto_corrige_se_deshace_y_no_cuenta_como_desconocida() {
        let mut e = typo_engine(TyposMode::Auto);
        assert_eq!(
            crate::sim::run_script(&mut e, "hoal tarbajo ").text(),
            "hola trabajo "
        );
        assert!(
            e.drain_signals()
                .iter()
                .all(|s| !matches!(s, Signal::UnknownWord { .. }))
        );
        let mut e = typo_engine(TyposMode::Auto);
        assert_eq!(
            crate::sim::run_script(&mut e, "hoal {deshacer}").text(),
            "hoal "
        );
        let signals = e.drain_signals();
        assert!(signals.iter().any(|s| matches!(
            s,
            Signal::CorrectionUndone { typed, fixed, kind: FixKind::Typo }
                if typed == "hoal" && fixed == "hola"
        )));
    }

    #[test]
    fn un_typo_que_siempre_acepta_se_corrige_aun_en_modo_suggest() {
        let learned = Arc::new(
            PersonalProfile::default().with_typos([("hoal".to_string(), "hola".to_string())], 0),
        );
        for mode in [TyposMode::Suggest, TyposMode::Auto] {
            let mut e = typo_engine(mode);
            e.set_profile(learned.clone());
            assert_eq!(crate::sim::run_script(&mut e, "hoal ").text(), "hola ");
        }
        // Sin lo aprendido, «suggest» no toca; con el modo apagado, tampoco.
        let mut e = typo_engine(TyposMode::Suggest);
        assert_eq!(crate::sim::run_script(&mut e, "hoal ").text(), "hoal ");
        let mut e = typo_engine(TyposMode::Off);
        e.set_profile(learned);
        assert_eq!(crate::sim::run_script(&mut e, "hoal ").text(), "hoal ");
    }

    #[test]
    fn ask_pregunta_por_un_typo_y_el_atajo_de_corregir_es_si() {
        let mut e = typo_engine(TyposMode::Ask);
        assert_eq!(crate::sim::run_script(&mut e, "hoal ").text(), "hoal ");
        assert_eq!(
            e.question(),
            Some(&Question::ConfirmFix {
                typed: "hoal".into(),
                fixed: "hola".into()
            })
        );
        assert_eq!(e.question_seq(), 1);
        assert_eq!(
            crate::sim::run_script(&mut e, "{ciclar}").text(),
            "hola ",
            "sí = corregir"
        );
        assert_eq!(e.question(), None);
    }

    #[test]
    fn ask_no_deja_de_preguntar_por_esa_palabra_y_no_cambia_el_texto() {
        let mut e = typo_engine(TyposMode::Ask);
        assert_eq!(
            crate::sim::run_script(&mut e, "hoal {deshacer}").text(),
            "hoal "
        );
        assert_eq!(e.question(), None);
        assert!(e.drain_signals().iter().any(|s| matches!(
            s,
            Signal::UserWord { word, accepted: false } if word == "hoal"
        )));
        // Más tarde, la misma palabra ya no pregunta.
        crate::sim::run_script(&mut e, "uno dos tres cuatro cinco seis siete hoal ");
        assert_eq!(e.question(), None);
    }

    #[test]
    fn ask_caduca_con_la_siguiente_tecla_y_espera_entre_preguntas() {
        let mut e = typo_engine(TyposMode::Ask);
        crate::sim::run_script(&mut e, "hoal x");
        assert_eq!(e.question(), None, "caducó");
        // Recién preguntado: otra palabra rota enseguida no pregunta.
        let mut e = typo_engine(TyposMode::Ask);
        crate::sim::run_script(&mut e, "hoal ");
        assert_eq!(e.question_seq(), 1);
        crate::sim::run_script(&mut e, "trabjo ");
        assert_eq!(e.question_seq(), 1, "enfriamiento");
    }

    #[test]
    fn ask_pregunta_si_aprender_una_palabra_a_la_segunda_vez() {
        let mut e = typo_engine(TyposMode::Ask);
        crate::sim::run_script(&mut e, "zorplax ");
        assert_eq!(e.question(), None, "la primera vez no");
        crate::sim::run_script(&mut e, "uno dos tres cuatro cinco seis siete zorplax ");
        assert_eq!(
            e.question(),
            Some(&Question::LearnWord {
                word: "zorplax".into()
            })
        );
        crate::sim::run_script(&mut e, "{ciclar}");
        assert!(e.drain_signals().iter().any(|s| matches!(
            s,
            Signal::UserWord { word, accepted: true } if word == "zorplax"
        )));
        // Aprendida en la sesión: ya no es desconocida.
        crate::sim::run_script(&mut e, "uno dos tres cuatro cinco seis siete zorplax ");
        assert!(e.drain_signals().iter().all(|s| !matches!(
            s,
            Signal::UnknownWord { word } if word == "zorplax"
        )));
    }

    #[test]
    fn suggest_y_off_nunca_preguntan() {
        for mode in [TyposMode::Suggest, TyposMode::Off] {
            let mut e = typo_engine(mode);
            crate::sim::run_script(&mut e, "hoal ");
            assert_eq!(e.question(), None);
        }
    }

    fn tilde_engine() -> Engine {
        let words = [
            "el", "él", "para", "nada", "más", "mas", "me", "de", "dé", "casa", "yo", "se", "sé",
            "eres", "tu", "tú",
        ];
        let mut grouped: std::collections::BTreeMap<String, Vec<Form>> = Default::default();
        for (i, w) in words.iter().enumerate() {
            grouped
                .entry(esgram_dictionary::strip_accents(w))
                .or_default()
                .push(Form {
                    text: (*w).to_string(),
                    rank: 10 + i as u16,
                });
        }
        Engine::new(Dictionary::from_entries(grouped.into_iter().collect()).unwrap())
    }

    #[test]
    fn la_tilde_diacritica_con_reglas_fijas() {
        let mut e = tilde_engine();
        assert_eq!(
            crate::sim::run_script(&mut e, "para el, nada mas ").text(),
            "para él, nada más "
        );
        let mut e = tilde_engine();
        assert_eq!(
            crate::sim::run_script(&mut e, "que me de casa yo se eres tu ").text(),
            "que me dé casa yo sé eres tú "
        );
    }

    #[test]
    fn la_tilde_diacritica_no_toca_lo_dudoso_y_se_deshace() {
        let mut e = tilde_engine();
        assert_eq!(
            crate::sim::run_script(&mut e, "para el casa lo de ayer ").text(),
            "para el casa lo de ayer "
        );
        let mut e = tilde_engine();
        assert_eq!(
            crate::sim::run_script(&mut e, "nada mas {deshacer}").text(),
            "nada mas "
        );
    }

    #[test]
    fn una_palabra_pegada_se_separa_y_se_deshace() {
        let mut e = typo_engine(TyposMode::Auto);
        assert_eq!(
            crate::sim::run_script(&mut e, "porfavor ").text(),
            "por favor "
        );
        let mut e = typo_engine(TyposMode::Auto);
        assert_eq!(
            crate::sim::run_script(&mut e, "porfavor {deshacer}").text(),
            "porfavor "
        );
        let mut e = typo_engine(TyposMode::Off);
        assert_eq!(
            crate::sim::run_script(&mut e, "porfavor ").text(),
            "porfavor "
        );
    }

    #[test]
    fn una_pegada_que_figura_en_el_lexico_tambien_se_separa() {
        let form = |t: &str, r: u16| Form {
            text: t.into(),
            rank: r,
        };
        let dict = Dictionary::from_entries(vec![
            ("aveces".into(), vec![form("aveces", 25_000)]),
            ("hola".into(), vec![form("hola", 300)]),
        ])
        .unwrap();
        let mut e = Engine::with_config(
            dict,
            EngineConfig {
                typos: TyposMode::Auto,
                ..EngineConfig::default()
            },
        );
        assert_eq!(
            crate::sim::run_script(&mut e, "hola aveces ").text(),
            "hola a veces "
        );
    }

    #[test]
    fn el_margen_aprendido_endurece_la_autocorreccion() {
        // «tarbajo» solo tiene un candidato, así que el margen no le afecta; lo que sí cambia es
        // el tope del puntaje con dos candidatos cercanos (ver `typos.rs`).
        let strict = Arc::new(PersonalProfile::default().with_typos([], 2));
        let mut e = typo_engine(TyposMode::Auto);
        e.set_profile(strict);
        assert_eq!(
            crate::sim::run_script(&mut e, "tarbajo ").text(),
            "trabajo "
        );
    }

    #[test]
    fn typos_auto_respeta_urls_mayusculas_y_la_excepcion_aprendida() {
        let mut e = typo_engine(TyposMode::Auto);
        assert_eq!(
            crate::sim::run_script(&mut e, "ver hoal.com ").text(),
            "ver hoal.com "
        );
        let mut e = typo_engine(TyposMode::Auto);
        assert_eq!(
            crate::sim::run_script(&mut e, "ver Hoal ").text(),
            "ver Hoal "
        );
        let mut e = typo_engine(TyposMode::Auto);
        e.set_profile(Arc::new(PersonalProfile::new(
            [("hoal".to_string(), "hola".to_string())],
            [],
            [],
        )));
        assert_eq!(crate::sim::run_script(&mut e, "hoal ").text(), "hoal ");
    }

    #[test]
    fn typos_suggest_solo_ofrece_con_el_atajo() {
        let mut e = typo_engine(TyposMode::Suggest);
        assert_eq!(crate::sim::run_script(&mut e, "hoal ").text(), "hoal ");
        let mut e = typo_engine(TyposMode::Suggest);
        assert_eq!(
            crate::sim::run_script(&mut e, "porqeu{ciclar}").text(),
            "porque"
        );
        let mut e = typo_engine(TyposMode::Off);
        assert_eq!(
            crate::sim::run_script(&mut e, "porqeu{ciclar}").text(),
            "porqeu"
        );
    }

    // ---- Inglés (S17a) ----

    fn english() -> Engine {
        let words = [
            "don't", "it's", "its", "I", "I'm", "we'll", "well", "Monday", "the", "dogs", "cat",
        ];
        let d = Dictionary::from_words_in(Language::EnUs, words);
        let mut e = Engine::with_config(
            d,
            EngineConfig {
                auto_close: true,
                retro_open: true,
                ..EngineConfig::default()
            },
        );
        e.set_user_names(Arc::default());
        e
    }

    fn en(text: &str) -> String {
        let mut e = english();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, text);
        screen
    }

    #[test]
    fn ingles_corrige_contracciones_sin_apostrofo() {
        assert_eq!(en("i dont know "), "I don't know ");
        assert_eq!(en("im here "), "I'm here ");
        assert_eq!(en("monday "), "Monday ");
    }

    #[test]
    fn ingles_respeta_lo_valido_y_lo_ambiguo() {
        // `its`/`it's` y `well`/`we'll` son válidas tal cual: no se tocan.
        assert_eq!(en("its fine "), "its fine ");
        assert_eq!(en("well see "), "well see ");
        assert_eq!(en("the cat "), "the cat ");
    }

    #[test]
    fn ingles_acepta_el_apostrofo_escrito_y_no_toca_comillas() {
        assert_eq!(en("don't "), "don't ");
        assert_eq!(en("it's "), "it's ");
        assert_eq!(en("don\u{2019}t "), "don\u{2019}t ");
        // comilla o posesivo pegado al final: nada.
        assert_eq!(en("dogs' "), "dogs' ");
        assert_eq!(en("'dont' "), "'dont' ");
    }

    #[test]
    fn ingles_no_inserta_signos_del_espanol() {
        assert_eq!(en("how are you? "), "how are you? ");
        assert_eq!(en("wow! "), "wow! ");
        let mut e = english();
        assert!(e.on_event(InputEvent::Char('\u{bf}')).is_empty());
    }

    #[test]
    fn espanol_sigue_igual_con_apostrofo_como_delimitador() {
        let mut e = engine();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "la accion's ");
        assert_eq!(screen, "la acción's ");
    }

    // ---- Varios idiomas y cambio en caliente (S18a) ----

    fn bilingual() -> Engine {
        let mut e = Engine::with_config(
            Dictionary::toy_es(),
            EngineConfig {
                auto_close: true,
                retro_open: true,
                ..EngineConfig::default()
            },
        );
        e.add_dictionary(Dictionary::from_words_in(
            Language::EnUs,
            ["don't", "I", "I'm", "the", "cat"],
        ));
        e
    }

    #[test]
    fn cambia_de_idioma_en_caliente_y_conserva_la_configuracion_pedida() {
        let mut e = bilingual();
        assert_eq!(e.language(), Language::Es419);
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "que? ");
        assert_eq!(screen, "¿qué? ", "en español abre ¿ retroactivamente");

        assert!(e.set_language(Language::EnUs));
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "i dont know? ");
        assert_eq!(
            screen, "I don't know? ",
            "en inglés: sin ¿ y con contracciones"
        );

        assert!(e.set_language(Language::Es419));
        // Tras cambiar no se sabe dónde empieza la oración: hace falta un inicio fiable.
        e.on_event(InputEvent::ResetAtStart);
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "que? ");
        assert_eq!(screen, "¿qué? ", "al volver a es-419 recupera ¿");
    }

    #[test]
    fn set_language_a_un_idioma_no_cargado_no_cambia_nada() {
        let mut e = engine();
        assert!(!e.has_language(Language::EnUs));
        assert!(!e.set_language(Language::EnUs));
        assert_eq!(e.language(), Language::Es419);
        assert!(e.set_language(Language::Es419));
    }

    #[test]
    fn cambiar_de_idioma_olvida_lo_escrito_y_resuelve_la_correccion_pendiente() {
        let mut e = bilingual();
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "accion "); // corrige y queda sin confirmar
        assert_eq!(screen, "acción ");
        e.set_language(Language::EnUs);
        let signals = e.drain_signals_tagged();
        assert!(
            signals.iter().all(|(l, _)| *l == Language::Es419),
            "la señal pendiente se emite con el idioma antiguo: {signals:?}"
        );
        assert!(
            signals
                .iter()
                .any(|(_, s)| matches!(s, Signal::CorrectionKept { .. }))
        );
        // lo escrito en curso se olvidó: la palabra nueva empieza limpia
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "im ");
        assert_eq!(screen, "I'm ");
    }

    #[test]
    fn senales_y_perfiles_van_por_idioma() {
        let mut e = bilingual();
        e.set_language(Language::EnUs);
        let mut screen = String::new();
        screen_after(&mut e, &mut screen, "dont ");
        e.on_event(InputEvent::Reset);
        e.set_language(Language::Es419);
        let tagged = e.drain_signals_tagged();
        assert!(!tagged.is_empty());
        assert!(
            tagged.iter().all(|(l, _)| *l == Language::EnUs),
            "{tagged:?}"
        );

        // un perfil guardado para el otro idioma se activa al cambiar, y no contamina al actual
        let profile = Arc::new(PersonalProfile::new([], ["zzz".to_string()], []));
        e.set_profile_for(Language::EnUs, profile);
        assert!(!e.profile.knows("zzz"));
        e.set_language(Language::EnUs);
        assert!(e.profile.knows("zzz"));
        e.set_language(Language::Es419);
        assert!(!e.profile.knows("zzz"));
    }

    // ---- Detección por oración (S18c) ----

    fn detecting() -> Engine {
        let mut e = bilingual();
        e.add_dictionary(Dictionary::from_words_in(
            Language::EnUs,
            ["don't", "I", "I'm", "the", "cat", "is", "on", "dog"],
        ));
        e.set_detect(true);
        e
    }

    fn typed_in(e: &mut Engine, text: &str) -> String {
        let mut screen = String::new();
        screen_after(e, &mut screen, text);
        screen
    }

    #[test]
    fn la_deteccion_cambia_al_ingles_y_deja_de_abrir_signos() {
        let mut e = detecting();
        e.on_event(InputEvent::ResetAtStart);
        // `the` y `is` suman en inglés: tras ellas el motor ya es inglés
        assert_eq!(typed_in(&mut e, "the cat is here? "), "the cat is here? ");
        assert_eq!(e.language(), Language::EnUs);
    }

    #[test]
    fn la_deteccion_apagada_no_cambia_nada() {
        let mut e = detecting();
        e.set_detect(false);
        e.on_event(InputEvent::ResetAtStart);
        assert_eq!(typed_in(&mut e, "the cat is here? "), "¿the cat is here? ");
        assert_eq!(e.language(), Language::Es419);
    }

    #[test]
    fn el_veto_evita_abrir_con_una_sola_palabra_inglesa() {
        let mut e = detecting();
        e.on_event(InputEvent::ResetAtStart);
        assert_eq!(typed_in(&mut e, "the? "), "the? ");
        assert_eq!(
            e.language(),
            Language::Es419,
            "una palabra no cambia el idioma"
        );
        // la oración siguiente, española, vuelve a abrir
        e.on_event(InputEvent::ResetAtStart);
        assert_eq!(typed_in(&mut e, "que? "), "¿qué? ");
    }

    #[test]
    fn el_idioma_decidido_es_pegajoso_pero_set_language_lo_reinicia() {
        let mut e = detecting();
        typed_in(&mut e, "the cat is here. ");
        assert_eq!(e.language(), Language::EnUs);
        typed_in(&mut e, "ok. ");
        assert_eq!(
            e.language(),
            Language::EnUs,
            "Enter/oraciones no vuelven solos"
        );
        assert!(e.set_language(Language::Es419));
        assert_eq!(e.language(), Language::Es419);
    }

    #[test]
    fn el_cambio_no_borra_lo_escrito_ni_cambia_el_idioma_de_la_senal_pendiente() {
        let mut e = detecting();
        e.on_event(InputEvent::ResetAtStart);
        typed_in(&mut e, "accion the is "); // corrige `accion` (es) y luego cambia a inglés
        assert_eq!(e.language(), Language::EnUs);
        e.on_event(InputEvent::Reset);
        let tagged = e.drain_signals_tagged();
        let kept = tagged
            .iter()
            .find(|(_, s)| matches!(s, Signal::CorrectionKept { .. }));
        assert_eq!(kept.map(|(l, _)| *l), Some(Language::Es419), "{tagged:?}");
    }

    #[test]
    fn sin_segundo_idioma_la_deteccion_no_hace_nada() {
        let mut e = engine();
        e.set_detect(true);
        assert_eq!(typed_in(&mut e, "the cat is here "), "the cat is here ");
        assert_eq!(e.language(), Language::Es419);
    }
}
