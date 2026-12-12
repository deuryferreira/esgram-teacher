//! Elección (pura) de dónde anclar el efecto visual: valida los rectángulos de cursor que
//! devuelven las distintas APIs, recuerda el último bueno por ventana y, si nada sirve, cae a
//! una referencia razonable (nunca a un ratón lejano de la ventana activa).

/// Rectángulo (izquierda, arriba, derecha, abajo) en píxeles físicos de pantalla.
pub type Rect4 = [i32; 4];

/// De dónde salió la posición elegida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Classic,
    Msaa,
    Uia,
    Cached,
    MouseInWindow,
    Window,
}

/// Una caché recuerda la posición solo este tiempo.
pub const CACHE_TTL_MS: u64 = 4000;
const CACHE_CAP: usize = 8;

/// ¿Es creíble que `r` sea el rectángulo de un cursor de texto?
/// `frame`: marco de la ventana en primer plano; `scale`: escala DPI del monitor.
pub fn sane(r: Rect4, frame: Option<Rect4>, scale: f32) -> bool {
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let max = (200.0 * scale) as i32;
    let min_h = (4.0 * scale) as i32;
    if w < 0 || w > max || h < min_h || h > max {
        return false;
    }
    if r[0] == 0 && r[1] == 0 {
        return false; // coordenadas a cero: la app no rellenó nada
    }
    match frame {
        Some(f) => intersects(r, grow(f, (16.0 * scale) as i32)),
        None => true,
    }
}

fn grow(r: Rect4, by: i32) -> Rect4 {
    [r[0] - by, r[1] - by, r[2] + by, r[3] + by]
}

fn intersects(a: Rect4, b: Rect4) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn contains(r: Rect4, p: (i32, i32)) -> bool {
    p.0 >= r[0] && p.0 < r[2] && p.1 >= r[1] && p.1 < r[3]
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    key: isize,
    rect: Rect4,
    at_ms: u64,
}

/// Últimas posiciones buenas, por ventana en primer plano (LRU de 8 con caducidad).
#[derive(Debug, Default)]
pub struct CaretCache {
    entries: Vec<Entry>,
}

impl CaretCache {
    pub fn put(&mut self, key: isize, rect: Rect4, now_ms: u64) {
        self.entries.retain(|e| e.key != key);
        self.entries.push(Entry {
            key,
            rect,
            at_ms: now_ms,
        });
        if self.entries.len() > CACHE_CAP {
            self.entries.remove(0);
        }
    }

    pub fn get(&self, key: isize, now_ms: u64) -> Option<Rect4> {
        self.entries
            .iter()
            .find(|e| e.key == key && now_ms.saturating_sub(e.at_ms) <= CACHE_TTL_MS)
            .map(|e| e.rect)
    }
}

/// Referencia cuando ninguna API dio un cursor: el ratón si está sobre la ventana; si no, un
/// punto a un tercio de la altura del marco, centrado. Sin marco, el ratón.
pub fn fallback(mouse: (i32, i32), frame: Option<Rect4>, scale: f32) -> (Rect4, Source) {
    let m = [
        mouse.0,
        mouse.1,
        mouse.0 + 1,
        mouse.1 + (18.0 * scale) as i32,
    ];
    match frame {
        Some(f) if contains(grow(f, (24.0 * scale) as i32), mouse) => (m, Source::MouseInWindow),
        Some(f) => {
            let x = (f[0] + f[2]) / 2;
            let y = f[1] + (f[3] - f[1]) / 3;
            ([x, y, x + 1, y + (18.0 * scale) as i32], Source::Window)
        }
        None => (m, Source::MouseInWindow),
    }
}

/// Elige: el primer candidato sano, luego la caché y, por último, el respaldo. Un candidato
/// sano se guarda en la caché.
pub fn choose(
    candidates: &[(Rect4, Source)],
    cache: &mut CaretCache,
    key: isize,
    mouse: (i32, i32),
    frame: Option<Rect4>,
    scale: f32,
    now_ms: u64,
) -> (Rect4, Source) {
    if let Some(&(r, s)) = candidates.iter().find(|(r, _)| sane(*r, frame, scale)) {
        cache.put(key, r, now_ms);
        return (r, s);
    }
    if let Some(r) = cache.get(key, now_ms)
        && sane(r, frame, scale)
    {
        return (r, Source::Cached);
    }
    fallback(mouse, frame, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Rect4 = [100, 100, 1100, 800];
    const GOOD: Rect4 = [500, 400, 502, 420];

    #[test]
    fn rechaza_cero_enorme_y_fuera_de_la_ventana() {
        assert!(sane(GOOD, Some(FRAME), 1.0));
        assert!(!sane([0, 0, 2, 20], Some(FRAME), 1.0));
        assert!(!sane([500, 400, 900, 420], Some(FRAME), 1.0)); // ancho 400
        assert!(!sane([500, 400, 502, 700], Some(FRAME), 1.0)); // alto 300
        assert!(!sane([500, 400, 502, 402], Some(FRAME), 1.0)); // alto 2
        assert!(!sane([3000, 400, 3002, 420], Some(FRAME), 1.0)); // otro monitor
    }

    #[test]
    fn monitor_con_origen_negativo() {
        let frame = [-1900, 100, -800, 800];
        assert!(sane([-1500, 400, -1498, 420], Some(frame), 1.0));
    }

    #[test]
    fn la_escala_ensancha_los_limites() {
        assert!(!sane([500, 400, 502, 640], Some(FRAME), 1.0));
        assert!(sane([500, 400, 502, 640], Some(FRAME), 2.0));
    }

    #[test]
    fn cache_caduca_y_se_separa_por_ventana() {
        let mut c = CaretCache::default();
        c.put(1, GOOD, 0);
        assert_eq!(c.get(1, 3000), Some(GOOD));
        assert_eq!(c.get(1, CACHE_TTL_MS + 1), None);
        assert_eq!(c.get(2, 10), None);
    }

    #[test]
    fn cache_con_tope() {
        let mut c = CaretCache::default();
        for k in 0..20 {
            c.put(k, GOOD, 0);
        }
        assert_eq!(c.get(0, 1), None);
        assert_eq!(c.get(19, 1), Some(GOOD));
    }

    #[test]
    fn el_raton_solo_si_esta_en_la_ventana() {
        let (_, s) = fallback((500, 400), Some(FRAME), 1.0);
        assert_eq!(s, Source::MouseInWindow);
        let (r, s) = fallback((1800, 50), Some(FRAME), 1.0);
        assert_eq!(s, Source::Window);
        assert_eq!(r[0], 600); // centro horizontal del marco
        assert_eq!(r[1], 100 + 700 / 3);
    }

    #[test]
    fn elige_candidato_sano_luego_cache_luego_respaldo() {
        let mut c = CaretCache::default();
        let bad = [0, 0, 1, 18];
        let (r, s) = choose(
            &[(bad, Source::Classic), (GOOD, Source::Uia)],
            &mut c,
            7,
            (0, 0),
            Some(FRAME),
            1.0,
            0,
        );
        assert_eq!((r, s), (GOOD, Source::Uia));
        let (r, s) = choose(
            &[(bad, Source::Classic)],
            &mut c,
            7,
            (0, 0),
            Some(FRAME),
            1.0,
            1000,
        );
        assert_eq!((r, s), (GOOD, Source::Cached));
        // Otra ventana sin caché ni candidatos: respaldo anclado a la ventana.
        let (_, s) = choose(&[], &mut c, 8, (5000, 5000), Some(FRAME), 1.0, 1000);
        assert_eq!(s, Source::Window);
        // Cache caducada.
        let (_, s) = choose(&[], &mut c, 7, (5000, 5000), Some(FRAME), 1.0, 9000);
        assert_eq!(s, Source::Window);
    }
}
