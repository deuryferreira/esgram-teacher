//! Composición de teclas muertas (puro). Con `ToUnicodeEx` + flag 0x4 el sistema no compone,
//! así que la tabla es nuestra.

/// Combina un acento "espaciado" (`´`, `¨`, `` ` ``, `^`, `~`...) con la letra siguiente.
pub fn compose(dead: char, base: char) -> Option<char> {
    let (from, to) = match dead {
        '´' | '\'' => ("aeiouyAEIOUY", "áéíóúýÁÉÍÓÚÝ"),
        '¨' | '"' => ("aeiouyAEIOUY", "äëïöüÿÄËÏÖÜŸ"),
        '`' => ("aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        '^' => ("aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        '~' => ("naoNAO", "ñãõÑÃÕ"),
        _ => return None,
    };
    from.chars()
        .position(|c| c == base)
        .and_then(|i| to.chars().nth(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabla_de_composicion() {
        assert_eq!(compose('´', 'a'), Some('á'));
        assert_eq!(compose('´', 'E'), Some('É'));
        assert_eq!(compose('\'', 'u'), Some('ú'));
        assert_eq!(compose('¨', 'u'), Some('ü'));
        assert_eq!(compose('"', 'U'), Some('Ü'));
        assert_eq!(compose('`', 'a'), Some('à'));
        assert_eq!(compose('^', 'o'), Some('ô'));
        assert_eq!(compose('~', 'n'), Some('ñ'));
        assert_eq!(compose('´', 'k'), None);
        assert_eq!(compose('x', 'a'), None);
    }
}
