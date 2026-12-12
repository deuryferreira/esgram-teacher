//! Simulador de pantalla con cursor para las pruebas del motor y de las frases reales.
//! No es API estable: `#[doc(hidden)]`.

use crate::{Command, EditAction, Engine, InputEvent};

/// Texto de una aplicación: lo que hay antes y después del cursor.
#[derive(Debug, Default, Clone)]
pub struct Screen {
    before: Vec<char>,
    after: Vec<char>,
}

impl Screen {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aplica las ediciones del motor como lo haría la capa de plataforma.
    pub fn apply(&mut self, actions: &[EditAction]) {
        for action in actions {
            match action {
                EditAction::Backspace(n) => {
                    for _ in 0..*n {
                        self.before.pop();
                    }
                }
                EditAction::Insert(text) => self.before.extend(text.chars()),
                EditAction::CursorLeft(n) => {
                    for _ in 0..*n {
                        if let Some(c) = self.before.pop() {
                            self.after.insert(0, c);
                        }
                    }
                }
                EditAction::Delete(n) => {
                    let n = (*n).min(self.after.len());
                    self.after.drain(..n);
                }
            }
        }
    }

    /// El usuario teclea `c`: aparece en pantalla y el motor responde.
    pub fn type_char(&mut self, engine: &mut Engine, c: char) {
        self.before.push(c);
        self.apply(&engine.on_event(InputEvent::Char(c)));
    }

    /// Lo que hay antes del cursor.
    pub fn before(&self) -> String {
        self.before.iter().collect()
    }

    /// Texto completo, sin marcar el cursor.
    pub fn text(&self) -> String {
        self.before.iter().chain(&self.after).collect()
    }

    /// Texto con `|` donde está el cursor.
    pub fn with_cursor(&self) -> String {
        let before: String = self.before.iter().collect();
        let after: String = self.after.iter().collect();
        format!("{before}|{after}")
    }

    /// Resultado para comparar con un esperado: con `|` solo si el esperado lo lleva.
    pub fn matching(&self, expected: &str) -> String {
        if expected.contains('|') {
            self.with_cursor()
        } else {
            self.text()
        }
    }
}

/// Reproduce `input` como lo haría el usuario. Marcadores: `{ciclar}` atajo, `{reset}` clic,
/// `{start}` campo vacío, `{bs}` retroceso, `{enter}`.
pub fn run_script(engine: &mut Engine, input: &str) -> Screen {
    let mut screen = Screen::new();
    let mut rest = input;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("{ciclar}") {
            screen.apply(&engine.on_command(Command::CorrectOrCycleLast));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{deshacer}") {
            screen.apply(&engine.on_command(Command::UndoLast));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{reset}") {
            screen.apply(&engine.on_event(InputEvent::Reset));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{start}") {
            screen.apply(&engine.on_event(InputEvent::ResetAtStart));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{bs}") {
            screen.before.pop();
            screen.apply(&engine.on_event(InputEvent::Backspace));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{enter}") {
            screen.before.push('\n');
            screen.apply(&engine.on_event(InputEvent::Char('\n')));
            rest = after;
        } else {
            let c = rest.chars().next().expect("no vacío");
            screen.before.push(c);
            screen.apply(&engine.on_event(InputEvent::Char(c)));
            rest = &rest[c.len_utf8()..];
        }
    }
    screen
}
