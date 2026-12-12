//! Diagnóstico: escribe "acción" con tres estrategias de inyección en la ventana activa.
//! Uso: ejecútalo, en 5 s pon el foco en el Bloc de notas y mira qué sale en cada línea.

#[cfg(windows)]
fn main() {
    use esgram_platform_win::plan::InputDesc;
    use esgram_platform_win::start;
    use std::time::Duration;

    let hook = start().expect("hook");
    println!("Pon el foco en el Bloc de notas: empiezo en 5 s...");
    std::thread::sleep(Duration::from_secs(5));
    let units: Vec<u16> = "acción".encode_utf16().collect();
    let pair = |u: u16| {
        [
            InputDesc::Unit { unit: u, up: false },
            InputDesc::Unit { unit: u, up: true },
        ]
    };
    let enter = [
        InputDesc::Vk {
            vk: 0x0D,
            scan: 0,
            extended: false,
            up: false,
        },
        InputDesc::Vk {
            vk: 0x0D,
            scan: 0,
            extended: false,
            up: true,
        },
    ];
    // A: todo en un solo SendInput
    let all: Vec<InputDesc> = units.iter().flat_map(|&u| pair(u)).collect();
    let _ = hook.inject(&all);
    let _ = hook.inject(&enter);
    // B: un SendInput por unidad, sin pausa
    for &u in &units {
        let _ = hook.inject(&pair(u));
    }
    let _ = hook.inject(&enter);
    // C: un SendInput por unidad, con 3 ms de pausa
    for &u in &units {
        let _ = hook.inject(&pair(u));
        std::thread::sleep(Duration::from_millis(3));
    }
    let _ = hook.inject(&enter);
    std::thread::sleep(Duration::from_millis(500));
    println!("Listo. Deberían ser 3 líneas 'acción'.");
}

#[cfg(not(windows))]
fn main() {}
