//! Agrupa `InputEvent` en palabras, para la demo de consola (puro).

use esgram_engine::InputEvent;

#[derive(Debug, Default)]
pub struct WordEcho {
    word: String,
}

impl WordEcho {
    /// Devuelve la palabra completa cuando un delimitador o un `Reset` la cierra.
    pub fn feed(&mut self, event: InputEvent) -> Option<String> {
        match event {
            InputEvent::Char(c) if c.is_alphabetic() => {
                self.word.push(c);
                None
            }
            InputEvent::Backspace => {
                self.word.pop();
                None
            }
            InputEvent::Char(_) | InputEvent::Reset | InputEvent::ResetAtStart => {
                (!self.word.is_empty()).then(|| std::mem::take(&mut self.word))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrupa_y_respeta_retroceso() {
        let mut e = WordEcho::default();
        for c in "casaa".chars() {
            assert_eq!(e.feed(InputEvent::Char(c)), None);
        }
        e.feed(InputEvent::Backspace);
        assert_eq!(e.feed(InputEvent::Char(' ')), Some("casa".into()));
        assert_eq!(e.feed(InputEvent::Char(' ')), None);
        e.feed(InputEvent::Char('x'));
        assert_eq!(e.feed(InputEvent::Reset), Some("x".into()));
    }
}
