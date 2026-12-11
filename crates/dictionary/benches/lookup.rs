//! Metas del Slice 2: cargar el diccionario < 100 ms y consultar una palabra < 50 µs.
//! Requiere `data/build/es-419.esgdict` (`esgram-dict fetch` y `esgram-dict build`).

use std::hint::black_box;
use std::path::PathBuf;

use criterion::{Criterion, criterion_group, criterion_main};
use esgram_dictionary::Dictionary;

fn dict_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/build/es-419.esgdict")
}

fn bench(c: &mut Criterion) {
    let path = dict_path();
    if !path.exists() {
        eprintln!("AVISO: falta {path:?}; benchmarks omitidos");
        return;
    }

    let mut load = c.benchmark_group("carga");
    load.sample_size(20);
    load.bench_function("Dictionary::load (es-419)", |b| {
        b.iter(|| Dictionary::load(black_box(&path)).unwrap())
    });
    load.finish();

    let dict = Dictionary::load(&path).unwrap();
    let mut lookup = c.benchmark_group("lookup");
    for (name, word) in [
        ("univoca (accion)", "accion"),
        ("ya correcta (casa)", "casa"),
        ("varias formas (esta)", "esta"),
        ("desconocida (zxqwv)", "zxqwv"),
        ("mayusculas (ACCION)", "ACCION"),
    ] {
        lookup.bench_function(name, |b| b.iter(|| dict.lookup(black_box(word))));
    }
    lookup.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
