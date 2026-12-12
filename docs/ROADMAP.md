# ESGRAM — Roadmap por slices

Cada **slice** es una rebanada vertical pequeña (1 sesión de pair programming, ~1–3 h, diff ≲ 300 líneas) que termina en algo **demostrable**. Detalle del flujo en [PAIR-PROGRAMMING.md](PAIR-PROGRAMMING.md); diseño técnico en [ARQUITECTURA.md](ARQUITECTURA.md).

Leyenda: ⬜ pendiente · 🟨 en curso · ✅ hecho

---

## Fase 0 — Fundaciones

### ✅ S0 · Entorno y esqueleto
- Instalar `rustup` (toolchain `stable-x86_64-pc-windows-msvc`) + Build Tools de Visual Studio (C++).
- `git init` propio en `ESGRAM-teacher` (hoy cuelga del repo de `dev/`, que está roto).
- Workspace de Cargo con `engine`, `dictionary`, `store`, `platform-win`, `dict-tools` y `app` (Tauri 2) vacíos.
- `rustfmt`, `clippy`, `.gitignore`, script `check` (fmt + clippy + test).
- **Demo:** `cargo test --workspace` en verde con un test trivial.

## Fase 1 — Motor puro (TDD, sin Windows)

### ✅ S1 · Tildes con diccionario de juguete
- `sin_tildes()`, índice de des-acentuación con ~200 palabras embebidas.
- `Engine::on_event` con buffer de palabra y límites (espacio, puntuación, Enter).
- Respeta mayúsculas: `Accion → Acción`, `ACCION → ACCIÓN`.
- **Demo:** test `"la accion " → [Backspace(7), Insert("acción ")]`.

### ✅ S2 · Diccionario real es-419
- `dict-tools`: descarga/lectura de Hunspell (RLA-ES) + lista de frecuencias → índice `fst`.
- Verificar y documentar licencias en `data/es-419/LICENSES.md`.
- Benchmarks (`criterion`): carga < 100 ms, búsqueda < 50 µs.
- **Demo:** CLI `esgram-cli corregir "la informacion del camion"` → `la información del camión`.
- **Resultado:** carga 6,7 ms, consulta ≈ 1 µs, 98 casos de oro. Ver ARQUITECTURA §5.1.

### ✅ S3 · Ambigüedades y contexto mínimo
- **Resultado:** lista curada (`overrides.tsv`: 16 `auto`, 18 `ciclo`, 6 `nunca`), contexto `¿`, ciclado y 33 frases reales. Ver ARQUITECTURA §5.2.
- Clasificación `Unívoca / Ambigua / Desconocida`.
- Regla de interrogativos/exclamativos tras `¿`/`¡` (`¿que` → `¿qué`).
- `Command::CorrectOrCycleLast`: ciclar formas por frecuencia (`publico → público → publicó → publico`).
- **Demo:** batería de tests con frases reales tuyas donde hoy borras palabras.

### ✅ S4 · Signos ¿? y ¡! en el motor
- Detector de inicio de oración.
- Modo autocierre (`¿` → `¿|?`) y salto sobre el cierre autoinsertado.
- Modo apertura retroactiva (`como estas?` → `¿cómo estás?`) solo con buffer confiable.
- **Demo:** tests de ambos modos + casos de buffer invalidado (no hace nada).

### ✅ S5 · Deshacer en el motor
- `Command::UndoLast` y "Retroceso inmediato deshace la autocorrección".
- **Demo:** tests de ida y vuelta (`accion␣` → `acción␣` → Retroceso → `accion`).

## Fase 2 — Windows, MVP usable a diario

### ✅ S6 · Hook de solo lectura
- `WH_KEYBOARD_LL` + `ToUnicodeEx` con flag `0x4` (teclas muertas intactas).
- `WH_MOUSE_LL` y cambio de foco → `Reset`.
- **Demo:** binario de consola que imprime las palabras que escribes en el Bloc de notas, sin romper `´ + a = á`.

### 🟨 S7 · Primera corrección real (implementada; verificación manual parcial)
- Ejecutor de `EditAction` con `SendInput` Unicode; ignorar eventos propios.
- Callback del hook solo encola; procesamiento en hilo aparte.
- **Demo:** escribir `accion ` en el Bloc de notas, Word, navegador y WhatsApp Desktop → `acción `.
- **Abierto:** al escribir `accion accion` rápido en el Bloc de notas apareció `nnnnnn` (sospecha: tecla retenida/repetida o fallo del Bloc de notas; la inyección Unicode suelta se comprobó bien). No reproducido con `--verbose`. Repetir en Word/Chrome/WhatsApp antes de dar S7 por cerrada.

### ✅ S8 · Atajos globales
- Ciclar/corregir, deshacer, activar/desactivar (ver atajos propuestos en ARQUITECTURA §7).
- **Demo:** los tres atajos funcionando en dos apps distintas.

### ✅ S9 · Exclusiones y seguridad
- Detección del `.exe` en primer plano + lista de exclusión (con valores por defecto).
- Campos de contraseña vía UI Automation → nunca actuar.
- **Demo:** no corrige en Windows Terminal ni en un campo de contraseña del navegador.

### 🟨 S10 · Bandeja + config persistente (implementada; falta verificación manual)
- `tray-icon`: activar/desactivar, abrir config, salir. Icono cambia según estado.
- `config.toml` en `%APPDATA%\esgram\` con recarga al guardar.
- Inicio con Windows (opcional).
- **🏁 Hito v0.1 (MVP):** lo usas todo el día en tu máquina.

## Fase 3 — Diccionario que aprende

### 🟨 S11 · Store local
- SQLite (`rusqlite`, `bundled`): correcciones aceptadas/deshechas, palabras desconocidas (sin texto crudo).
- Motor: `Signal` + `Engine::drain_signals()`; hilo escritor por lotes; filtro de privacidad en el store; cuarentena de 1,5 s; `[privacy] learn`; «Borrar lo aprendido…» en la bandeja; `esgram-cli stats|clear`.
- Pendiente: verificación manual (ver ARQUITECTURA §8.1). Solo **registra**: usar las señales es S12.

### 🟨 S11.5 · Efecto visual
- Píldora «glass» animada junto al cursor al **reemplazar** (acento verde, subrayado que se despliega) y al **deshacer** (ámbar, flecha, movimiento inverso). Ventana superpuesta propia: ESGRAM no puede animar el texto real.
- `[effects] enabled / style = "glass" | "minimal"`; respeta «reducir animaciones», tema claro/oscuro y alto contraste; no se muestra en apps excluidas, contraseñas ni pantalla completa.
- Posición fiable (cursor clásico → MSAA → UIA → caché → ventana), salida anticipada al seguir escribiendo y contador `×N` en ráfagas. Ver ARQUITECTURA §8.2.
- Demo sin hook: `esgram-fx-demo` (`--dump <dir>` guarda fotogramas). Pendiente: verificación manual en Notepad/Chrome/Word y a 150 % de DPI.

### 🟨 S12 · Aprendizaje por señales
- 2 deshacer de la misma corrección → excepción. Desconocida repetida N veces → diccionario personal.
- Frecuencias personales para desempatar al ciclar.
- Hecho: `PersonalProfile` en el motor, cálculo puro en el store, recarga en caliente, `[learning]`, `esgram-cli aprendido|olvidar`. Ver ARQUITECTURA §8.3. Pendiente: verificación manual.

### 🟨 S12.5 · Nombres propios y apellidos (va antes de S13)
_Hecho (falta verificación manual): ver ARQUITECTURA §8.2b. La lista curada trae ~870 entradas (Wikidata no etiqueta más); `Martinez` ya funcionaba en el CLI._
Plan (Opus). Paso 0: comprobar por qué `Martinez` no se corrige en la app (el CLI sí): ¿excepción S12 en `esgram-cli aprendido` o `.esgdict` viejo junto al exe?; fijar casos en `golden.tsv`.
- **Hallazgo:** RLA-ES trae variantes sin tilde (`Jose`, `Maria`, `Angel`) → `Correct`; `maria` → `maría` pierde la mayúscula; faltan `Efrain`, `Tobias`, `Gaston`.
- **Capa nueva `Names`** (`dictionary/src/names.rs`, no reutiliza `Overrides`): curada (embebida) + del usuario (`Arc<Names>` recargable en caliente).
- **Precedencia:** `nombres.txt` > excepción S12 > `overrides.tsv` > lista curada > léxico.
- **Archivo del usuario** `%APPDATA%\esgram\nombres.txt`: `Martínez` (forma correcta), `jose → José`, o `Jose` (respetar tal cual). Se aplica aunque se teclee en minúscula. Errores con número de línea; recarga ~2 s; no emite señales (no entra a `learn.db`).
- **Lista curada** `data/es-419/nombres.tsv` (`clave<TAB>forma<TAB>auto|ciclo`), de **Wikidata (CC0)**: `esgram-dict names-fetch` (SPARQL fijo, manual, 19 países) guarda un snapshot con SHA-256; `esgram-dict names` lo convierte de forma determinista (≥10 portadores, ~100–250 KB). Descartados RENAPER (solo Argentina, solo nombres, CC-BY) e INE/INEGI (sin licencia clara).
- **Seguridad:** solo autocorrige sola si es `auto`, lo escrito empieza en mayúscula y la minúscula sin tilde **no** es palabra válida. Si no, solo entra al ciclo (`Tomas`, `Lucia`, `Cesar`); `Rosa`/`Pilar` no se tocan; `jose` en minúscula no se autocorrige.
- **No hacer:** capitalizar lo tecleado en minúscula desde la lista curada, guardar nombres en `learn.db`, leer el archivo en el hilo del hook, SPARQL en el build, cambiar `.esgdict`, corregir algo que no sean tildes.

### 🟨 S13 · Contexto por bigramas
_Hecho (falta verificación manual): ver ARQUITECTURA §8.4. Pendiente: S13b (contexto derecho) y lista curada de contexto._
- Aprender, de la forma elegida al ciclar, qué forma quiere el usuario según la palabra de la **izquierda** (`todo esta` → `está`). El contexto derecho (`esta bien`) queda para S13b (corrección diferida hacia atrás).
- **Privacidad:** conjunto cerrado de palabras objetivo (claves `ciclo` de `overrides.tsv` + `contexto.tsv`, ~30); la vecina solo se guarda si es frecuente (rango ≤ 3000), en minúscula y pegada por un espacio. Sin hash, sin trigramas, sin hora.
- **Señal** `Signal::ContextChoice{prev,typed,form,outcome}`; esquema SQLite v2 (`bigrams`, migración 0→1→2, tope 20 000 filas).
- **Umbrales:** orden si `chosen − rejected ≥ 2`; autocorrección solo con `chosen ≥ 4`, ≥ 2 días, ratio ≥ 0,9 y `rejected < 2`; dos deshacer la apagan. `[learning] context_order`, `context_auto`, `context_after`.
- **Motor:** `Line::prev_word()`; `PersonalProfile.context`; primero solo ordena el ciclo, luego autocorrige tras `context_auto`. Curada pequeña `contexto.tsv` (`todo esta` → `está`, `a el` → `él`).
- **No hacer:** corregir hacia atrás, consultar SQLite desde el motor, ampliar el conjunto objetivo a todo el léxico.

### 🟨 S14 · Errores más allá de tildes (opt-in)
_Hecho (falta verificación manual): ver ARQUITECTURA §8.5. `[typos] mode`: off (defecto) / suggest / auto. Además: «Reiniciar ESGRAM» en el menú de la bandeja._
- SymSpell distancia 1 para typos frecuentes (`porqeu → porque`), solo con muy alta confianza.
- **🏁 Hito v0.5.**

## Fase 4 — Configuración y pulido

### 🟨 S15 · Ventana de configuración (Tauri 2)
El contrato es `config.toml`: la ventana (`esgram-settings.exe`, otro proceso) lo edita con `toml_edit` conservando comentarios; el residente lo recarga solo.
- ✅ **S15a · Base + General:** `platform-win::config_edit` (parche con lista blanca, validado con `config::parse`, 7 tests), escritura atómica y control de conflicto por `stamp`, comandos `get_state/save/reset_defaults`, UI sin framework (CSP estricta), página General y Acerca de, menú «Configuración…» en la bandeja, `esgram-settings.exe` excluido por defecto. Falta probar dentro de Tauri real (`cd app; npx tauri dev`).
- ✅ **S15b · Atajos + Aplicaciones excluidas** (selector de apps abiertas con `EnumWindows`, grabador de atajos, interruptores de las de fábrica).
- ✅ **S15c · Aprendizaje y privacidad + Diccionario personal** (`nombres.txt`, lo aprendido con «Olvidar» y «Borrar todo»).
- ✅ **S15d · Estadísticas**, aviso «ESGRAM no está en ejecución», documentación de build.

### 🟨 S16 · Instalador y v1.0
Plan (Inno Setup 6, instalación por usuario sin admin; el MSI de Tauri no sirve porque el residente es `esgram.exe`). El instalador nunca escribe la clave Run (la gestiona `autostart::sync`) ni borra `%APPDATA%\esgram`.
- ✅ **S16a · Versión 1.0.0** única en `[workspace.package]` (y `tauri.conf.json`), recurso de versión y copyright en `esgram.exe`.
- ✅ **S16b · `esgram --quit`**: pide cerrar la instancia viva (WM_CLOSE a `ESGRAM_TRAY`) y espera ≤ 10 s; sin instancia sale con 0.
- ✅ **S16c · `installer/esgram.iss`**: compila (`dist\ESGRAM-1.0.0-setup.exe`, 9 MB). Probado en carpeta temporal: instala sin admin, actualiza encima cerrando el residente, desinstala sin restos y conserva `%APPDATA%\esgram`.
- ✅ **S16d · Inicio automático desde el instalador**: casilla opcional que ejecuta `esgram --autostart-on` (crea `config.toml` si falta y deja `[startup] enabled = true`); la clave Run la sigue escribiendo `autostart::sync`. Probado con un `%APPDATA%` aislado.
- 🟨 **S16e · `scripts\release.ps1`**: verifica versión (Cargo = Tauri), tests, compila, regenera el diccionario (determinista, sha256 fijado en `data/es-419/esgdict.sha256`), compila el instalador y escribe `dist\SHA256SUMS.txt`. Sintaxis comprobada; falta una ejecución completa (la política de scripts de PowerShell lo impide aquí).
- ✅ **S16f · README de usuario, CHANGELOG y `docs/CHECKLIST-v1.md`.** Firma de código: se omite en v1.0 (README documenta SmartScreen). Falta completar la checklist manual y etiquetar `v1.0.0`.
- **🏁 Hito v1.0.**

## Fase 5 — Inglés y multilenguaje

### ⬜ S17 · Perfil `en-US`
- Reglas propias: apóstrofos (`dont → don't`), `i → I`, sin tildes.

### ⬜ S18 · Selección de idioma
- Idioma por app y detección por oración (heurística de palabras frecuentes).

## Fase 6 — Conector de IA (por lotes)

### ⬜ S19 · Paquetes de diccionario
- Formato abierto de import/export por nicho (médico, legal, tecnología...).

### ⬜ S20 · Conector de IA
- Envía solo listas de palabras + nicho; recibe una propuesta de cambios que apruebas. Proveedor intercambiable.

---

## Dependencias entre slices

```
S0 → S1 → S2 → S3 → S4 → S5 ──┐
             S6 → S7 ─────────┴→ S8 → S9 → S10 (MVP)
                                          └→ S11 → S12 → S13 → S14 → S15 → S16 (v1.0)
                                                                          └→ S17 → S18
                                                                          └→ S19 → S20
```
S6 (hook de solo lectura) puede adelantarse en paralelo a S2–S5 si quieres ver Windows antes.
