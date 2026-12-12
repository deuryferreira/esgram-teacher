# ESGRAM

Corrector ortográfico de escritorio para Windows que funciona en cualquier aplicación: añade las tildes que faltan mientras escribes, abre y cierra `¿?` y `¡!`, y aprende de tu uso. **Sin IA y sin salir de tu equipo**: no usa red ni envía nada.

- Idiomas: español de Latinoamérica e inglés de EE. UU. (se elige en Configuración → General y se aplica al guardar; cada idioma aprende por separado; también puedes fijar un idioma por programa, activar la detección por oración en Configuración → Aplicaciones, o cambiarlo a mano desde el icono de la bandeja). En inglés corrige contracciones sin apóstrofo (`dont` → `don't`, `im` → `I'm`) y `i` → `I`; `¿¡` y los errores de tecleo son solo del español.
- Atajos para corregir/ciclar, deshacer y activar/desactivar.
- Lista de aplicaciones excluidas (terminales, escritorio remoto y gestores de contraseñas ya vienen excluidos; los campos de contraseña se ignoran siempre).
- Aprende de tus correcciones: si deshaces una, deja de aplicarla; respeta tus palabras propias y tus nombres.

## Instalación

1. Descarga `ESGRAM-<versión>-setup.exe` y, si quieres, verifica su suma con `Get-FileHash .\ESGRAM-<versión>-setup.exe` frente a `SHA256SUMS.txt`.
2. Ejecútalo. Se instala **solo para tu usuario**, sin permisos de administrador, en `%LOCALAPPDATA%\Programs\ESGRAM`.
3. Marca «Iniciar ESGRAM con Windows» si quieres que arranque solo.

El instalador no está firmado: Windows SmartScreen puede mostrar «Windows protegió su PC». Pulsa **Más información → Ejecutar de todas formas**.

## Uso

ESGRAM vive en la bandeja del sistema (junto al reloj). Clic derecho en su icono: activar/desactivar, **Configuración…**, editar nombres, reiniciar y salir.

| Atajo (por defecto) | Acción |
|---|---|
| `Ctrl+Shift+Espacio` | Corregir la palabra anterior; pulsa otra vez para ver la siguiente forma (`esta → está → esta`) |
| `Ctrl+Shift+Retroceso` | Deshacer la última corrección |
| `Ctrl+Shift+F9` | Activar o desactivar la autocorrección |

Cada atajo se cambia en **Configuración → Atajos**. Además, `Retroceso` justo después de una autocorrección la deshace.

**Configuración…** abre la ventana de ajustes: general, atajos, aplicaciones excluidas (con selector de las que tienes abiertas), aprendizaje y privacidad, diccionario personal (`nombres.txt`) y estadísticas. Los cambios se aplican en un par de segundos.

## Tus datos

Todo está en `%APPDATA%\esgram`: `config.toml` (configuración, editable a mano y con comentarios), `nombres.txt` (nombres propios y apellidos) y `learn.db` (lo aprendido: solo palabras sueltas, nunca frases). Desinstalar **no** los borra; bórralos a mano si quieres empezar de cero. En **Configuración → Aprendizaje** puedes olvidar palabras o borrar todo lo aprendido.

## Desinstalar

Configuración de Windows → Aplicaciones → ESGRAM → Desinstalar. El instalador cierra el programa antes de quitarlo.

## Documentación

- [Roadmap por slices](docs/ROADMAP.md) · [Arquitectura](docs/ARQUITECTURA.md) · [Cómo trabajamos](docs/PAIR-PROGRAMMING.md)
- [Lista de comprobación de la v1.0](docs/CHECKLIST-v1.md) · [Cambios](CHANGELOG.md) · [Licencias de datos](data/es-419/LICENSES.md) · [en-US](data/en-US/LICENSES.md)

## Desarrollo

```powershell
cd app; npm install; cd ..   # una vez: CLI de Tauri
./check.ps1                   # fmt + clippy + tests

# Diccionario real (una vez; descarga ~2 MB, verifica SHA-256, genera ~9 MB en data/build/)
cargo run --release -p esgram-dict-tools -- fetch
cargo run --release -p esgram-dict-tools -- build
cargo run --release -p esgram-cli -- corregir "la informacion del camion"

cargo run -p esgram-desktop   # el corrector residente (bandeja)
cd app; npx tauri dev         # la ventana de configuración

# Release: instalador en dist\ (requiere Inno Setup 6)
powershell -ExecutionPolicy Bypass -File .\scripts\release.ps1
```
