//! Lista de exclusión de aplicaciones y regla de "ante la duda, excluido" (puro, S9).

use std::collections::BTreeSet;

/// Programas donde ESGRAM nunca actúa por omisión: terminales (corregir comandos los rompe),
/// escritorio remoto (el teclado lo decide el equipo remoto) y gestores de contraseñas.
const DEFAULTS: &[&str] = &[
    "windowsterminal.exe",
    "openconsole.exe",
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wsl.exe",
    "mintty.exe",
    "putty.exe",
    "mstsc.exe",
    "keepass.exe",
    "keepassxc.exe",
    "1password.exe",
    "bitwarden.exe",
    // La ventana de ajustes: corregir lo que se escribe en el editor de nombres lo dañaría.
    "esgram-settings.exe",
];

/// Las exclusiones de fábrica, en el orden de la lista (para mostrarlas en la ventana de ajustes).
pub fn default_names() -> &'static [&'static str] {
    DEFAULTS
}

/// Nombre de ejecutable en minúsculas y sin ruta; añade `.exe` si no tiene extensión.
pub fn normalize(exe: &str) -> Option<String> {
    let name = exe.trim().rsplit(['\\', '/']).next()?.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    Some(if name.contains('.') {
        name
    } else {
        format!("{name}.exe")
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExclusionList {
    names: BTreeSet<String>,
}

impl Default for ExclusionList {
    fn default() -> Self {
        Self::defaults()
    }
}

impl ExclusionList {
    pub fn defaults() -> Self {
        Self::from_names(DEFAULTS.iter().copied())
    }

    pub fn from_names<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            names: names
                .into_iter()
                .filter_map(|n| normalize(n.as_ref()))
                .collect(),
        }
    }

    pub fn insert(&mut self, exe: &str) {
        if let Some(n) = normalize(exe) {
            self.names.insert(n);
        }
    }

    pub fn remove(&mut self, exe: &str) -> bool {
        normalize(exe).is_some_and(|n| self.names.remove(&n))
    }

    pub fn matches(&self, exe: &str) -> bool {
        normalize(exe).is_some_and(|n| self.names.contains(&n))
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// Resultado de preguntar a UI Automation si el elemento enfocado es de contraseña.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// No se pudo saber (fallo, tiempo agotado, elemento de otro proceso...).
    Unknown,
    Ok(bool),
}

/// ¿Hay que abstenerse de actuar? Ante la duda, sí: equivocarse hacia "no excluido" puede
/// retener y alterar una contraseña; hacia el otro lado solo cuesta una corrección perdida.
pub fn excluded(
    exe: Option<&str>,
    list: &ExclusionList,
    uia_password: Probe,
    classic_password: bool,
) -> bool {
    let Some(exe) = exe else {
        return true;
    };
    list.matches(exe) || uia_password != Probe::Ok(false) || classic_password
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_mayusculas_rutas_y_extension() {
        assert_eq!(
            normalize("WindowsTerminal.EXE").as_deref(),
            Some("windowsterminal.exe")
        );
        assert_eq!(normalize(r"C:\x\Pwsh.exe").as_deref(), Some("pwsh.exe"));
        assert_eq!(normalize("/c/x/cmd.exe").as_deref(), Some("cmd.exe"));
        assert_eq!(normalize("cmd").as_deref(), Some("cmd.exe"));
        assert_eq!(normalize(""), None);
        assert_eq!(normalize("   "), None);
    }

    #[test]
    fn la_lista_por_defecto_coincide_sin_subcadenas() {
        let l = ExclusionList::defaults();
        assert_eq!(l.len(), default_names().len());
        assert!(l.matches("esgram-settings.exe"));
        assert!(l.matches("WindowsTerminal.exe"));
        assert!(l.matches(r"C:\Windows\System32\cmd.exe"));
        assert!(!l.matches("xcmd.exe"));
        assert!(!l.matches("notepad.exe"));
    }

    #[test]
    fn insertar_y_quitar() {
        let mut l = ExclusionList::from_names(["Code.exe"]);
        assert!(l.matches("code.exe"));
        l.insert("Obsidian");
        assert!(l.matches("obsidian.exe"));
        assert!(l.remove("CODE.EXE"));
        assert!(!l.remove("code.exe"));
        assert!(!l.matches("code.exe"));
    }

    #[test]
    fn ante_la_duda_se_excluye() {
        let l = ExclusionList::defaults();
        let ok = Probe::Ok(false);
        assert!(!excluded(Some("notepad.exe"), &l, ok, false));
        assert!(excluded(None, &l, ok, false));
        assert!(excluded(Some("cmd.exe"), &l, ok, false));
        assert!(excluded(Some("notepad.exe"), &l, Probe::Unknown, false));
        assert!(excluded(Some("notepad.exe"), &l, Probe::Ok(true), false));
        assert!(excluded(Some("notepad.exe"), &l, ok, true));
    }
}
