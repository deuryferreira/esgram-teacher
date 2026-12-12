# ESGRAM — Cómo trabajamos: pair programming por slices

## Roles (rotan por slice o dentro del slice)

| Modo | Driver (teclado) | Navigator | Cuándo |
|---|---|---|---|
| **Tú manejas** | Tú | Claude: guía, revisa, explica Rust | Lógica del motor, partes donde quieres aprender/dominar el código |
| **Claude maneja** | Claude | Tú: decides, cuestionas, apruebas | Boilerplate, FFI de Windows, scripts de diccionario |

Al empezar cada slice decimos explícitamente quién maneja.

## Modelos

- **Planificación** (kickoff, diseño, decisiones): Opus.
- **Ejecución** (código, tests, comandos): Sonnet.

## Ciclo de un slice

1. **Kickoff (5 min)** — leemos el slice del [ROADMAP](ROADMAP.md): objetivo, criterios de aceptación, qué queda **fuera**. Si es más grande que una sesión, lo partimos.
2. **Rojo** — primero el test (o el script de demo manual en slices de Windows).
3. **Verde** — lo mínimo para pasar. Nada de "ya que estamos".
4. **Refactor** — limpiar con los tests en verde (`fmt`, `clippy`).
5. **Demo** — se ejecuta en vivo: test, CLI o escribiendo en una app real.
6. **Cierre** — commit (`S<n>: <resumen>`), marcar ✅ en el roadmap, 2–3 líneas de retro en la sección de abajo (qué salió bien, qué cambiar, deuda detectada).

## Definition of Done

- [ ] Criterios de aceptación del slice cumplidos y demostrados.
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings` y `cargo test --workspace` en verde.
- [ ] Sin texto del usuario guardado en disco ni en logs.
- [ ] Roadmap actualizado; decisiones nuevas anotadas en ARQUITECTURA.md.

## Reglas de convivencia

- Slices pequeños > slices perfectos. Si algo no entra, va a un slice nuevo.
- Las decisiones con trade-off se discuten antes de escribir código, no después.
- Los casos reales que te molestan (palabras que siempre corriges a mano) se convierten en tests.

## Retros

- **S0:** Rust 1.100 vía winget, workspace con 5 crates + app Tauri 2. `check.ps1` en verde y la ventana abre. Nota: la primera compilación de Tauri tarda ~2 min.
- **S1:** `Dictionary` (índice de des-acentuación, ~200 palabras) + `Engine` con buffer de palabra. 17 tests. Aprendizaje: una palabra con tilde sin su forma sin tilde en la lista (`mí` sin `mi`) se autocorrige mal; el diccionario real (S2) debe incluir ambas formas. Convención del motor: el delimitador ya está escrito, así que se borra palabra + delimitador. Deuda: el conteo de `Backspace` es en caracteres, no en UTF-16 (revisar en S7).
- **S2:** fetch con hashes, expansor Hunspell propio (719k formas, `spellbook` rechazó 0), índice `.esgdict` (8,57 MB, determinista), backend fst, CLI y 98 casos de oro. Carga 6,7 ms, consulta ≈ 1 µs. Aprendizajes: (1) las banderas de RLA-ES son emojis; se indexan por su primer carácter. (2) El léxico trae nombres propios (`Dificil`) que volvían "válida" a `dificil`: se arregló con la regla de capitalización, y lo encontró el CLI exploratorio, no los tests; por eso el `golden.tsv` es obligatorio. (3) Las frecuencias de subtítulos no separan `pagina`/`numero` (typos) de `mas`/`solo` (ambigüedad real): pasa a S3. Deuda: en `from_bytes` se copia el blob (8 MB); irrelevante a 6,7 ms.
- **S3:** excepciones curadas con 3 reglas (`auto`/`ciclo`/`nunca`), contexto `¿` como módulo puro, y `CorrectOrCycleLast` con memoria de la última palabra y su cola. ~89 tests, 112 casos de oro, 33 frases reales. Aprendizajes: (1) el validador de la lista curada atrapó dos errores míos (`criticó` y `envio` no pertenecían a su clave) y seis entradas `auto` redundantes que la base ya cubría; sin ese test habrían quedado como ruido. (2) Opus no cubrió Enter: lo decidí yo (no corregir ni recordar), porque en un chat el mensaje ya salió. (3) Dos de mis expectativas de prueba estaban mal (`envio` es ambigua, no válida; tres ciclos desde `acción` dan `accion`): el motor tenía razón. Deuda: `esta` en `¿Dónde esta el número?` queda sin tilde hasta tener bigramas (S13).
- **S4:** `Line` como única fuente de verdad (antes `last` + `word` + `sentence` por separado), `EngineConfig` (autocierre y apertura retroactiva, ambos opcionales), acciones `CursorLeft`/`Delete` y simulador de pantalla con cursor compartido. 68 tests del motor + 4 baterías de frases reales (63 casos). Aprendizajes: (1) la invariante "línea + palabra = pantalla" la rompió un bug real que el test de invariantes atrapó (tras reescribir faltaba registrar el `¿` en la línea). (2) La heurística de abreviaturas "≤3 letras" tragaba `voy.`; ahora es lista conocida + mayúscula corta. (3) `check.ps1` falla si la política de ejecución bloquea scripts; correr fmt/clippy/test directamente. Deuda: `¿hola{reset}?` duplica `?`; ejecutar el deshacer es S5; el costo de reescribir 160 caracteres en apps reales se mide en S7.
- **S5:** `Command::UndoLast` y Retroceso inmediato que deshace autocorrecciones, contexto y apertura retroactiva; un nivel, con `Origin::Undone` y `protected` para no recorregir. 80 tests del motor, todos en verde a la primera gracias a la tabla de casos de Opus (U1–U11, B1–B12) y al invariante línea+palabra=pantalla. Aprendizaje: la decisión de diseño clave (no reanudar la palabra tras deshacer) vino del plan, no de depurar. Deuda: si en S7 la plataforma se traga el Retroceso del usuario habrá que reponer el delimitador; "deshecho" aún no alimenta el aprendizaje (S11).
- **S6:** crate `platform-win` con lógica pura (17 tests: teclas muertas, AltGr, atajos, inyectados, foco) y FFI de solo lectura (`windows-sys`, un hilo de hook + canal). Compiló y pasó clippy a la primera; el hook se instala en esta máquina (smoke test de 3 s). Aprendizaje: separar el traductor puro del `ToUnicodeEx` permitió probar teclas muertas y AltGr sin teclado real. **No verificado:** el comportamiento con teclado real en Bloc de notas/Chrome/Word (checklist manual en ARQUITECTURA §7.1); `´´` queda por confirmar. Deuda: si algún día el callback tarda >1 s Windows retira el hook en silencio (hoy solo encola).
  - *Verificación manual S6 (usuario, teclado latinoamericano):* `´`+`a` = `á` y AltGr+Q = `@` confirmados con la demo. `´´` también confirmado por el usuario. Sin probar: US-Internacional, apps elevadas.
- **S7 (en curso):** `esgram-live` une hook → motor → `SendInput`. El plan de Opus cambió el diseño clave: en vez de inyectar tras dejar pasar el delimitador (orden no garantizado) se suprime y se reproduce, con plegado, retención en ráfagas, watchdog y UIPI. 28 tests en platform-win (gate y planificador puros, planes comparados con el simulador del motor); clippy y todos los tests en verde. **Sin probar con teclado real** (supresión de teclas global: probar con cuidado, Ctrl+C sale).

## Retro S8 · Atajos globales
- **Salió bien:** el plan de Opus detectó que el `Reset` del traductor mataría el contexto antes del comando; se resolvió marcando la tecla en el hook. `Engine::set_auto` hace que ciclar funcione con la autocorrección apagada.
- **Verificado a mano** en el Bloc de notas (ciclar, deshacer, interruptor). Pendiente: Chrome/Word. Sigue abierto el `nnnnnn` de S7 en el Bloc de notas.

## Retro S9 · Exclusiones y seguridad
- **Decisión clave:** fail-safe — `EXCLUDED=true` por defecto y solo se baja con una evaluación completa y vigente; UIA vive en un hilo aparte (el callback del hook no puede bloquear). Se añadió el crate `windows` solo para UIA.
- **Verificado a mano:** terminal y campos de contraseña excluidos. Aviso: tras cada clic o cambio de foco hay unos ms sin corrección.

## Retro S10 · Bandeja + config
- **Decisión clave:** el proceso residente no es Tauri (mínimo, sin WebView); la ventana de ajustes será otro proceso que solo edita `config.toml`. `runner` extraído para compartir el bucle entre consola y bandeja.
- **Pendiente:** verificación manual (primer arranque, edición del archivo en caliente, config inválida, exclusión por `apps`, inicio con Windows, segunda instancia, salir). Hito v0.1 = usarlo un día entero.

## Marca e icono
- **Hecho con** el skill `logo-design`: tres conceptos (e con acento, ¿, E con acento); elegido A, y finalmente el usuario aportó su propia imagen (e serif blanca 3D sobre turquesa con acento naranja), que es la que se usa: icono de la app, `.exe`, Tauri y máscaras de la bandeja. Sin versión vectorial por ahora. Archivos en `brand/`; el icono se incrusta en `esgram.exe`, sustituye a los de Tauri y se dibuja en la bandeja con el color del estado.
- **Graphify** ya estaba instalado; se generó `graphify-out/` (grafo AST del código; docs e imágenes quedaron fuera por coste). Está en `.gitignore`.
