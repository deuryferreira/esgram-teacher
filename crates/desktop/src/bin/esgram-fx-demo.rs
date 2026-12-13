//! Demo del efecto visual, sin hook ni corrector: lanza los efectos junto al cursor de texto
//! (o del ratón) para probarlos a mano.
//!
//! ```text
//! esgram-fx-demo                      reemplazo y luego deshacer
//! esgram-fx-demo --word camion:camión --undo
//! esgram-fx-demo --burst 3            tres efectos seguidos (prueba la fusión)
//! esgram-fx-demo --style minimal
//! esgram-fx-demo --caret             imprime cada segundo de dónde sale la posición del cursor
//! ```
#[cfg(not(windows))]
fn main() {
    eprintln!("solo funciona en Windows");
}

#[cfg(windows)]
fn main() {
    use esgram_desktop::fx;
    use esgram_platform_win::config::{EffectsCfg, FxStyle};
    use esgram_platform_win::effect::{Effect, FxKind};
    use std::time::Duration;

    let mut from = "camion".to_string();
    let mut to = "camión".to_string();
    let mut dump: Option<String> = None;
    let (mut undo_only, mut burst, mut style, mut delay) = (false, 1usize, FxStyle::Glass, 3u64);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--word" => {
                if let Some((f, t)) = args
                    .next()
                    .as_deref()
                    .and_then(|w| w.split_once(':'))
                    .map(|(f, t)| (f.to_string(), t.to_string()))
                {
                    (from, to) = (f, t);
                }
            }
            "--undo" => undo_only = true,
            "--dump" => dump = args.next(),
            "--burst" => burst = args.next().and_then(|n| n.parse().ok()).unwrap_or(3),
            "--style" => {
                style = if args.next().as_deref() == Some("minimal") {
                    FxStyle::Minimal
                } else {
                    FxStyle::Glass
                }
            }
            "--caret" => {
                use esgram_platform_win::caret_pick::CaretCache;
                let mut cache = CaretCache::default();
                println!("Coloca el cursor en otra app (3 s para cambiar de ventana)…");
                std::thread::sleep(Duration::from_secs(3));
                loop {
                    let now = esgram_platform_win::effect::clock_ms();
                    let (r, src) = esgram_platform_win::locate_caret(
                        Duration::from_millis(200),
                        false,
                        &mut cache,
                        now,
                    );
                    println!("{src:?}  {r:?}");
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            "--delay" => delay = args.next().and_then(|n| n.parse().ok()).unwrap_or(3),
            _ => {}
        }
    }
    if let Some(dir) = dump {
        dump_frames(&dir, &from, &to);
        return;
    }
    fx::ignore_exclusion(true);
    let handle = fx::spawn(EffectsCfg {
        enabled: true,
        style,
        motion: esgram_platform_win::config::FxMotion::Light,
        fps: 30,
        clickable: false,
    });
    let effect = |kind: FxKind| {
        let (f, t) = if kind == FxKind::Replace {
            (&from, &to)
        } else {
            (&to, &from)
        };
        Effect {
            kind,
            from: Some(f.as_str().into()),
            to: Some(t.as_str().into()),
            hint: None,
        }
    };
    println!("Pon el cursor de texto en otra ventana: el efecto aparece en {delay} s.");
    std::thread::sleep(Duration::from_secs(delay));
    if undo_only {
        handle.show(effect(FxKind::Undo));
    } else {
        for _ in 0..burst {
            handle.show(effect(FxKind::Replace));
            std::thread::sleep(Duration::from_millis(350));
        }
        std::thread::sleep(Duration::from_millis(1400));
        handle.show(effect(FxKind::Undo));
    }
    std::thread::sleep(Duration::from_millis(1600));
    handle.shutdown();
}

/// Escribe fotogramas de muestra (`.bgra` + `.txt` con el tamaño) para revisarlos sin ventana.
#[cfg(windows)]
fn dump_frames(dir: &str, from: &str, to: &str) {
    use esgram_desktop::fx::{anim::Timeline, sprite, theme};
    use esgram_platform_win::config::FxStyle;
    use esgram_platform_win::effect::{Effect, FxKind};
    std::fs::create_dir_all(dir).ok();
    for (light, kind, t) in [
        (false, FxKind::Replace, 400.0),
        (true, FxKind::Replace, 400.0),
        (false, FxKind::Undo, 400.0),
        (true, FxKind::Undo, 400.0),
        (false, FxKind::Replace, 40.0),
        (false, FxKind::Replace, 950.0),
    ] {
        let (f, t_) = if kind == FxKind::Replace {
            (from, to)
        } else {
            (to, from)
        };
        let e = Effect {
            kind,
            from: Some(f.into()),
            to: Some(t_.into()),
            hint: None,
        };
        let pal = theme::pick(light, false, FxStyle::Glass, kind);
        let sp = sprite::build(&e, &pal, 1.5, 1);
        let tl = Timeline::new(0.0, kind == FxKind::Undo, false);
        let Some(fr) = tl.sample(t) else { continue };
        let canvas = sp.frame_canvas(fr.underline);
        let bgra = canvas.to_bgra(sp.anchor, 1.0, fr.dy * 1.5, fr.opacity);
        let name = format!(
            "{dir}/{}_{}_{}",
            if light { "claro" } else { "oscuro" },
            if kind == FxKind::Replace {
                "reemplazo"
            } else {
                "deshacer"
            },
            t as i32
        );
        std::fs::write(format!("{name}.bgra"), bgra).ok();
        std::fs::write(format!("{name}.txt"), format!("{} {}", canvas.w, canvas.h)).ok();
    }
}
