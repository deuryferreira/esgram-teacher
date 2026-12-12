//! Colocación de la píldora respecto al cursor de texto (lógica pura).

/// Rectángulo (izquierda, arriba, derecha, abajo) en píxeles de pantalla.
pub type Rect4 = [i32; 4];

/// Esquina superior izquierda de la **ventana** del efecto.
///
/// - `caret`: rectángulo del cursor de texto.
/// - `pill`: (ancho, alto) de la píldora; `margin`: margen del sprite alrededor de la píldora.
/// - `gap`: separación entre la píldora y el cursor.
/// - `work`: área útil del monitor.
///
/// La píldora va centrada sobre el cursor (algo desplazada a la izquierda para quedar sobre la
/// palabra), por encima de él; si no cabe arriba, por debajo. Se mantiene dentro de `work`.
pub fn place(caret: Rect4, pill: (i32, i32), margin: i32, gap: i32, work: Rect4) -> (i32, i32) {
    let (pw, ph) = pill;
    let mut x = caret[0] - pw / 3;
    let max_x = (work[2] - pw - 4).max(work[0] + 4);
    x = x.clamp(work[0] + 4, max_x);

    let above = caret[1] - gap - ph;
    let y = if above >= work[1] + 2 {
        above
    } else {
        let below = caret[3] + gap;
        below.min(work[3] - ph - 2).max(work[1] + 2)
    };
    (x - margin, y - margin)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect4 = [0, 0, 1920, 1040];
    const PILL: (i32, i32) = (120, 30);

    #[test]
    fn arriba_si_cabe() {
        let (x, y) = place([500, 400, 502, 420], PILL, 28, 6, WORK);
        assert_eq!(x + 28, 500 - 40);
        assert_eq!(y + 28, 400 - 6 - 30);
    }

    #[test]
    fn abajo_en_el_borde_superior() {
        let (_, y) = place([500, 10, 502, 30], PILL, 28, 6, WORK);
        assert_eq!(y + 28, 30 + 6);
    }

    #[test]
    fn limites_izquierdo_y_derecho() {
        let (x, _) = place([0, 400, 2, 420], PILL, 28, 6, WORK);
        assert_eq!(x + 28, 4);
        let (x, _) = place([1915, 400, 1917, 420], PILL, 28, 6, WORK);
        assert_eq!(x + 28, 1920 - 120 - 4);
    }

    #[test]
    fn segundo_monitor_con_origen_negativo() {
        let work = [-1920, 0, 0, 1040];
        let (x, y) = place([-1000, 500, -998, 520], PILL, 28, 6, work);
        assert_eq!((x + 28, y + 28), (-1040, 464));
        let (x, _) = place([-5, 500, -3, 520], PILL, 28, 6, work);
        assert_eq!(x + 28, -124);
    }

    #[test]
    fn con_dpi_alto_todo_escala() {
        // 150 %: píldora 180×45, hueco 9
        let (x, y) = place([600, 600, 603, 630], (180, 45), 42, 9, WORK);
        assert_eq!((x + 42, y + 42), (600 - 60, 600 - 9 - 45));
    }
}
