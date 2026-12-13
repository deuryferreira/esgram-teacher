//! Eventos del efecto visual (lógica pura). Llevan, como mucho, **una palabra suelta**: el texto
//! que el motor reescribió (oraciones enteras, signos o espacios) nunca sale del runner.

use std::ops::Range;

/// Longitud máxima, en caracteres, de una palabra mostrada.
const MAX_WORD: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxKind {
    /// ESGRAM cambió una palabra (corrección automática o ciclo).
    Replace,
    /// El usuario deshizo un cambio.
    Undo,
    /// ESGRAM pregunta (S21j): el texto no ha cambiado; la píldora ofrece la respuesta.
    Ask,
}

/// Qué mostrar. `to` es lo que ahora hay en pantalla; `from`, lo que había antes. Ambos son
/// `None` si no se pueden mostrar con seguridad (el efecto va entonces sin texto).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effect {
    pub kind: FxKind,
    pub from: Option<Box<str>>,
    pub to: Option<Box<str>>,
    /// Texto secundario tras la palabra (en `Ask`: los atajos de sí y no).
    pub hint: Option<Box<str>>,
}

/// Efecto de una pregunta del motor: `from → to` para un typo, o solo la palabra a aprender.
pub fn ask_effect(from: Option<&str>, to: &str, hint: &str) -> Option<Effect> {
    let to = single_word(to)?;
    Some(Effect {
        kind: FxKind::Ask,
        from: from
            .and_then(single_word)
            .filter(|f| *f != to)
            .map(Into::into),
        to: Some(to.into()),
        hint: Some(hint.into()),
    })
}

use std::sync::OnceLock;
use std::sync::atomic::AtomicU8;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static ANSWER: AtomicU8 = AtomicU8::new(0);

/// Respuesta con el ratón a la pregunta de la píldora (S21k). Despierta al bucle del corrector,
/// que puede estar esperando una tecla.
pub fn post_answer(yes: bool) {
    ANSWER.store(if yes { 1 } else { 2 }, Ordering::SeqCst);
    mark_typed(); // la píldora de la pregunta se despide
    crate::wake();
}

/// Recoge la respuesta pendiente, si la hay: `Some(true)` = sí.
pub fn take_answer() -> Option<bool> {
    match ANSWER.swap(0, Ordering::SeqCst) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Milisegundos desde el primer uso (≥ 1), reloj común del runner y del hilo del efecto.
pub fn clock_ms() -> u64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

static LAST_TYPED: AtomicU64 = AtomicU64::new(0);

/// El usuario acaba de teclear algo (sin corrección): el efecto en pantalla puede irse.
pub fn mark_typed() {
    LAST_TYPED.store(clock_ms(), Ordering::Relaxed);
}

/// Instante (`clock_ms`) de la última pulsación que escribe, o 0 si no hubo.
pub fn last_typed_ms() -> u64 {
    LAST_TYPED.load(Ordering::Relaxed)
}

/// ¿Esta tecla escribe o borra texto? (letras, dígitos, espacio, Intro, Retroceso y signos).
/// Los modificadores sueltos, las flechas y las teclas de función no cuentan.
pub fn is_typing_key(vk: u16) -> bool {
    matches!(vk, 0x08 | 0x0D | 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF)
}

/// Una palabra suelta: solo letras, de 1 a `MAX_WORD` caracteres.
fn single_word(s: &str) -> Option<&str> {
    let s = s.trim_end_matches(|c: char| !c.is_alphabetic());
    let n = s.chars().count();
    (1..=MAX_WORD).contains(&n).then_some(())?;
    s.chars().all(char::is_alphabetic).then_some(s)
}

/// Efecto de un cambio `before → after` (los textos de `Edit`, con su delimitador). `None`:
/// no hay nada que mostrar (p. ej. la inserción del cierre `?` autoinsertado).
pub fn word_effect(kind: FxKind, before: &str, after: &str) -> Option<Effect> {
    if before.is_empty() || after.is_empty() {
        return None;
    }
    let (from, to) = match (single_word(before), single_word(after)) {
        (Some(f), Some(t)) if f != t => (Some(f.into()), Some(t.into())),
        _ => (None, None),
    };
    Some(Effect {
        kind,
        from,
        to,
        hint: None,
    })
}

/// Rango, en caracteres de `to`, de lo que cambió respecto a `from` (prefijo y sufijo comunes).
pub fn diff_span(from: &str, to: &str) -> Range<usize> {
    let f: Vec<char> = from.chars().collect();
    let t: Vec<char> = to.chars().collect();
    let prefix = f.iter().zip(&t).take_while(|(a, b)| a == b).count();
    let max_suffix = f.len().min(t.len()) - prefix;
    let suffix = f
        .iter()
        .rev()
        .zip(t.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    prefix..t.len() - suffix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_respuesta_con_el_raton_se_recoge_una_vez() {
        assert_eq!(take_answer(), None);
        ANSWER.store(2, Ordering::SeqCst);
        assert_eq!(take_answer(), Some(false));
        assert_eq!(take_answer(), None);
        ANSWER.store(1, Ordering::SeqCst);
        assert_eq!(take_answer(), Some(true));
    }

    fn texts(e: &Effect) -> (Option<&str>, Option<&str>) {
        (e.from.as_deref(), e.to.as_deref())
    }

    #[test]
    fn palabra_suelta_sin_delimitador() {
        let e = word_effect(FxKind::Replace, "camion ", "camión ").unwrap();
        assert_eq!(texts(&e), (Some("camion"), Some("camión")));
        let e = word_effect(FxKind::Undo, "camion,", "camión,").unwrap();
        assert_eq!(e.kind, FxKind::Undo);
        assert_eq!(texts(&e), (Some("camion"), Some("camión")));
    }

    #[test]
    fn oraciones_y_cosas_raras_van_sin_texto() {
        for (b, a) in [
            ("la accion, ", "la acción, "),
            ("hola mundo ", "hola mundo!"),
            ("¿que hora es?", "¿qué hora es?"),
            ("a1b2 ", "a1b3 "),
        ] {
            let e = word_effect(FxKind::Replace, b, a).unwrap();
            assert_eq!(texts(&e), (None, None), "{b:?}");
        }
        let largo = "a".repeat(30);
        let e = word_effect(FxKind::Replace, &format!("{largo} "), &format!("{largo}b ")).unwrap();
        assert_eq!(texts(&e), (None, None));
    }

    #[test]
    fn sin_efecto_si_no_hay_antes_o_despues() {
        assert!(word_effect(FxKind::Replace, "", "?").is_none());
        assert!(word_effect(FxKind::Undo, "x", "").is_none());
    }

    #[test]
    fn rango_que_cambio() {
        assert_eq!(diff_span("camion", "camión"), 4..5);
        assert_eq!(diff_span("accion", "acción"), 4..5);
        assert_eq!(diff_span("esta", "está"), 3..4);
        assert_eq!(diff_span("igual", "igual"), 5..5);
        assert_eq!(diff_span("a", "ab"), 1..2);
    }

    #[test]
    fn teclas_que_escriben() {
        for vk in [0x41, 0x5A, 0x30, 0x20, 0x08, 0x0D, 0xBF, 0xBA] {
            assert!(is_typing_key(vk), "{vk:#x}");
        }
        for vk in [0x10, 0x11, 0x12, 0xA0, 0xA2, 0x25, 0x70, 0x1B, 0x5B] {
            assert!(!is_typing_key(vk), "{vk:#x}");
        }
        mark_typed();
        assert!(last_typed_ms() >= 1);
    }
}
