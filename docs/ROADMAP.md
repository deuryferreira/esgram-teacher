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

### 🟨 S17 · Perfil `en-US`
Reglas propias: apóstrofos (`dont → don't`, `im → I'm`), `i → I`, sin tildes y sin `¿¡`. Las ambiguas (`its`/`it's`, `well`/`we'll`, `were`/`we're`, `ill`) no se autocorrigen: solo ciclo. Sin mayúscula tras punto, sin ortografía británica y sin gramática (`your`/`you're`).
- ✅ **S17a · Idioma en el núcleo:** `Language { Es419, EnUs }` en `esgram-dictionary` (clave de búsqueda por idioma: sin tildes en es, sin apóstrofos en en), el motor trata `'`/`’` como parte de la palabra tras una letra en en-US, `¿¡` y typos apagados fuera de es-419, `dogs'` y comillas pegadas no se tocan. Probado con un diccionario de juguete.
- ✅ **S17b · Datos y build:** `data/en-US/SOURCES.toml` (Hunspell en_US de SCOWL fijado a un commit de `wooorm/dictionaries` + FrequencyWords `en_50k`, todo con SHA-256), `esgram-dict fetch|expand|build --lang en-US` (`lang.rs` describe cada idioma), `'` interior aceptado en `build_entries` (rango de `don't` tomado de `dont`), `Overrides::parse_in`/`builtin_en_us` con `overrides.tsv` curado (negaciones y pronombres `auto`, `its/well/were…` `ciclo`, `i → I`), `golden.tsv` (39 casos) contra el `.esgdict` real, índice de 1,5 MB reproducible con hash en `data/en-US/esgdict.sha256`. `Lookup` ya no corrige cuando la regla `auto` da lo mismo que lo escrito.
- ✅ **S17c · Config, aprendizaje e instalador:** `language = "es-419"|"en-US"` validado (`Config.language`), el residente carga `en-US.esgdict` con sus overrides (sin nombres propios), `learn.db` (es, sin migrar) / `learn-en-US.db`, cambiar de idioma pide reiniciar (`NeedsRestart`), selector en Configuración → General (`language` editable con ruta de un elemento; idiomas sin diccionario salen deshabilitados), componente opcional «english» en `esgram.iss` y `release.ps1` construye y verifica el hash de ambos diccionarios, `i.e.` no pasa a `I.e.`, batería `frases.tsv` de en-US contra el motor. Pendiente de probar en vivo: teclado US-Internacional (`'` tecla muerta) y la ventana de ajustes con el selector.
- ⬜ **S17d · Typos en inglés (opt-in).**
- Riesgo: teclado US-International (`'` es tecla muerta); verificar `dead.rs`.

### ✅ S18 · Selección de idioma
Plan (Opus): varios idiomas cargados a la vez; idioma por app; detección por oración opt-in con veto contra falsos positivos.
- ✅ **S18a · Motor con varios idiomas y cambio en caliente:** `Engine::add_dictionary`, `set_language` (resuelve la corrección pendiente con el idioma viejo y olvida lo escrito), `language`, `has_language`; configuración pedida (`base_config`) separada de la efectiva (máscara por idioma: sin `¿¡` ni typos fuera de es-419); perfil y nombres de usuario por idioma (`set_profile_for`, `set_user_names_for`); señales con idioma (`drain_signals_tagged`). El residente carga el idioma por defecto al arrancar y los demás en segundo plano (`Control::AddDictionary`), cambiar `language` en `config.toml` ya no reinicia (solo si ese diccionario no está cargado), un escritor de aprendizaje por idioma (`LearnHandles`, `Quarantine` con idioma) y `dictionary = '…'` solo vale para el idioma por defecto. Sin probar en vivo con el hook real.
- ✅ **S18b · Idioma por app:** `[languages]` con una lista de programas por idioma (`en-US = ["slack.exe"]`; una app en dos listas es error), `Config::language_for_app`, el hilo UIA publica el programa en primer plano (`FG_APP`) **antes** de bajar `EXCLUDED` (nunca se corrige con el idioma de la app anterior), el bucle llama a `set_language` al cambiar de app y al aplicar la configuración (un idioma sin diccionario cargado se ignora), sección «Idioma por aplicación» en la página Aplicaciones. Sin probar en vivo con el hook real ni la UI en la ventana.
- ✅ **S18c · Detección por oración (opt-in, `[languages] detect = false`):** `engine/src/detect.rs` puro con listas de palabras funcionales exclusivas de cada idioma (las ambiguas como `a`, `me`, `no`, `he`, `do` no puntúan; un test garantiza que las listas no se solapan), cambio si la evidencia del otro idioma es ≥ 2 y supera en ≥ 2 a la actual, `¿¡` decide es, la evidencia se olvida al acabar la oración pero el idioma decidido es pegajoso. La palabra que dispara el cambio se corrige con el idioma anterior; el cambio no borra lo escrito y la señal pendiente conserva su idioma. Veto: con evidencia del otro idioma y ninguna del actual no se abre `¿`, ni typos ni contexto aprendido (`the?` no recibe `¿`). Solo actúa con los dos diccionarios cargados. Baterías reales de es y en pasan idénticas con detección activa, y «how are you?» en modo es no recibe `¿`. Interruptor en Configuración → Aplicaciones.
- ✅ **S18d · Visibilidad y cambio manual:** `Notice::Language` → el tooltip de la bandeja añade «· English (US)» cuando el idioma activo es inglés, y el menú tiene «Cambiar a English (US)» / «Cambiar a español» (`Control::ToggleLanguage`). El cambio manual aguanta el foco que roba el propio menú (las ventanas de ESGRAM no reinician el idioma) y acaba al cambiar de programa (`LanguageSync`, con tests). Sin probar en vivo.

## Fase 5b — Corrección más inteligente, píldora que pregunta y animación ligera

Plan de Opus (S21). Línea base medida: typos acierta 99,43 % pero cubre 60,7 %; `[typos] mode` viene en `off`; la animación repinta cada vblank ~1 s (más de la mitad de los fotogramas son idénticos). Hallazgo previo: el evaluador no mide las clases Substitute/Extra, ni errores con tilde, y casi no mide falsos positivos → **S21a va primero**.

| # | Rebanada | Aceptación | Riesgo |
|---|---|---|---|
| ✅ S21a | Evaluador v2 (matriz clase × longitud, mezcla realista, errores con tilde, negativos `typos_neg.txt`) | Hecho. Línea base: global 99,39 % / 59,5 % de cobertura; por clase ≥97,9 % (suelo 97,5 % hasta S21d); **origen con tilde: solo 4,8 % de cobertura**; omisiones de 5–6 letras: 24 fallos y ningún acierto (se «corrigen» como otra clase); 224 negativos, 2 tocados (`firmware`, `chamos`, ya en `typos_no_tocar.txt`) | — |
| ✅ S21b | Animación: traza (`ESGRAM_FX_TRACE=1` → `%TEMP%\esgram-fx-trace.log`), pausa sin fotogramas en la permanencia, alfa constante y posición de la ventana (el bitmap solo se rehace al crecer el subrayado), sin escala, ~30 fps, 780 ms | Medido con `esgram-fx-demo` en release: 10–12 fotogramas pintados (antes ≈62 a 60 Hz), 0 en la permanencia, p95 ≈0,7 ms (no llega a la meta de 0,3 ms: pesan los fotogramas del subrayado). CPU por efecto no medible aún (contador de 15 ms). Sin verificar a ojo ni con DPI mixto | Bajo-medio |
| ⬜ S21c | `[effects] motion = full/light/static` y `fps`; remoto o batería → static; cachés de fuente/tema/un solo `build` | Tests de config; en RDP queda static | Bajo |
| ⬜ S21d | Puntuación de canal ruidoso por clase de error, tildes tecleadas (solo sugerir/preguntar), mayúscula al inicio de oración | Cobertura +8 puntos con precisión ≥99,5 % por clase; baterías y golden intactos | Medio (sobreajuste: calibrar y probar con semillas distintas) |
| ⬜ S21e | Errores ortográficos del español (`Class::Spelling`: b/v, c/s/z, g/j, h, ll/y, rr…) | Precisión ≥99 % en la clase fonética; negativos sin cambio | Medio (empates → van a preguntar) |
| ⬜ S21f | Typos aprendidos (3 elecciones en 2 días → auto) y umbral adaptativo por tasa de deshacer | Tests de `derive`; un deshacer lo anula | Bajo |
| ⬜ S21g | `typos.tsv` ampliado (3 letras y pegadas: «a veces», «por favor»…) con generador y revisión humana | ≥60 entradas revisadas; «nose» solo pregunta | Bajo |
| ⬜ S21h | Default `mode = "suggest"` y modo `"ask"` en el parser | Quien tenga `off` explícito no cambia | Muy bajo |
| ⬜ S21i | Preguntas en el motor (puro): `ConfirmFix`, `LearnWord`, `ConfirmException`; Sí = Ctrl+Shift+Espacio, No = Ctrl+Shift+Retroceso; caduca con cualquier tecla; `user_words` en learn.db | Baterías sí/no/ignorar; migración de `user_version` probada | Medio (undo y `unconfirmed`) |
| ⬜ S21j | Píldora que pregunta (`FxKind::Ask`, `FxMsg::Close`), con anti-fatiga: no con tecleo rápido, cooldown 20 s, máx. 12/h, retroceso tras ignoradas | Prueba en vivo: sin robo de foco, watchdog sin disparos | Medio |
| ⬜ S21k | Clic opcional (`[ask] click`, default off): ventana interactiva sin activar; exceptuar sus clics del hook de ratón | `GetForegroundWindow` igual antes y después | Alto (compatibilidad) |
| ⬜ S21l | Typos en en-US (`TypoData` por idioma, teclado US) | Evaluador en-US ≥99 % | Medio |
| ⬜ S21m | Distancia 2 compuesta solo para sugerir y preguntar | ≤2 ms por palabra | Medio |

Decisiones: no usar Tab/Esc sueltos para responder (los atajos sin modificador están prohibidos a propósito); partición de palabras pegadas y errores entre palabras reales («a ver»/«haber») nunca en auto; para toda rebanada de typos, golden y baterías idénticas y tabla del evaluador v2 en el CHANGELOG.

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
