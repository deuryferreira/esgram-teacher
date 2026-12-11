# ESGRAM

Corrector ortográfico de escritorio en Rust que funciona en cualquier aplicación de Windows: añade las tildes que faltan, cierra los signos `¿?` y `¡!`, y aprende de tu uso, todo sin IA y sin salir de tu equipo.

- Idioma: español de Latinoamérica (inglés en una fase posterior).
- Atajos para corregir, deshacer y activar/desactivar.
- Lista de aplicaciones excluidas.

## Documentación

- [Roadmap por slices](docs/ROADMAP.md)
- [Arquitectura](docs/ARQUITECTURA.md)
- [Cómo trabajamos (pair programming)](docs/PAIR-PROGRAMMING.md)

Estado: **S3 completado**. Próximo paso: Slice 4 (signos ¿? y ¡! en el motor).

## Desarrollo

```powershell
cd app; npm install; cd ..   # una vez: CLI de Tauri
./check.ps1                   # fmt + clippy + tests

# Diccionario real (una vez; descarga ~2 MB, verifica SHA-256, genera ~9 MB en data/build/)
cargo run --release -p esgram-dict-tools -- fetch
cargo run --release -p esgram-dict-tools -- build
cargo run --release -p esgram-cli -- corregir "la informacion del camion"
cargo run -p esgram-app       # abre la ventana
```
