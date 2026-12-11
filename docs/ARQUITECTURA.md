# ESGRAM — Arquitectura

Corrector ortográfico de escritorio, en Rust, que corrige mientras escribes en **cualquier aplicación** (Windows primero). Sin IA en la v1: diccionario local que aprende de tu uso.

## 1. Principios

1. **El motor no conoce el sistema operativo.** Toda la lógica (diccionario, reglas, signos ¿? ¡!, deshacer) vive en un crate puro, 100 % testeable con `cargo test`. El SO solo aporta teclas y ejecuta acciones.
2. **Ante la duda, no corregir.** Una corrección automática errónea cuesta más que una tilde faltante. Solo se autocorrige lo **unívoco**; lo ambiguo (`esta/está`, `si/sí`) se resuelve con atajo o con contexto aprendido de alta confianza.
3. **Privacidad por diseño.** Esto técnicamente es un hook de teclado global: **nunca se guarda texto crudo**, solo estadísticas a nivel de palabra (aceptadas, deshechas, desconocidas). Todo local. Cuando llegue la IA, solo se envían listas de palabras, nunca lo que escribiste.
4. **Multilenguaje desde el diseño, español en la implementación.** Existe un `LanguageProfile` desde el inicio, pero solo se implementa `es-419`.

## 2. Vista general

```
┌──────────────────────── app (bandeja + config) ────────────────────────┐
│  tray / ventana de configuración / carga de config / ciclo de vida     │
└───────────────┬────────────────────────────────────────┬───────────────┘
                │                                        │
      ┌─────────▼─────────┐                    ┌─────────▼─────────┐
      │   platform-win    │  teclas/eventos →  │      engine       │
      │ hook LL teclado   │ ─────────────────▶ │ buffer de palabra │
      │ SendInput Unicode │ ◀───────────────── │ reglas, signos    │
      │ app en 1er plano  │  Vec<EditAction>   │ deshacer, perfil  │
      │ UIA (contraseñas) │                    └─────────┬─────────┘
      └───────────────────┘                              │ consulta / aprende
                                               ┌─────────▼─────────┐
                                               │ dictionary + store│
                                               │ índice fst (base) │
                                               │ SQLite (usuario)  │
                                               └─────────▲─────────┘
                                                         │ genera
                                               ┌─────────┴─────────┐
                                               │    dict-tools     │  (build time)
                                               │ Hunspell + frec.  │
                                               └───────────────────┘
```

## 3. Workspace de Cargo

```
esgram/
├─ Cargo.toml                 # workspace
├─ crates/
│  ├─ engine/                 # PURO. Sin dependencias de SO.
│  ├─ dictionary/             # carga del índice base + capa personal
│  ├─ store/                  # SQLite (rusqlite): eventos y aprendizaje
│  ├─ platform-win/           # hook, SendInput, foreground app, UIA
│  └─ dict-tools/             # binario CLI: construye los diccionarios
├─ app/                       # binario final: bandeja + config + wiring
├─ data/
│  ├─ es-419/                 # fuentes (Hunspell, frecuencias) + licencias
│  └─ build/                  # artefactos generados (.fst)
└─ docs/
```

## 4. Contrato central del motor

El motor recibe eventos y devuelve **acciones de edición**. Esto lo hace testeable sin Windows:

```rust
pub enum InputEvent {
    Char(char),          // carácter ya resuelto (incluye á, ñ, ¿ ...)
    Backspace,
    Reset,               // clic, flechas, cambio de foco, Ctrl+algo → buffer inválido
}

pub enum EditAction {
    Backspace(usize),    // borrar n caracteres
    Insert(String),      // escribir texto Unicode
    CursorLeft(usize),   // mover cursor (autocierre de ¿? / ¡!)
}

pub enum Command { CorrectOrCycleLast /* S3 */, UndoLast /* S5 */, ToggleAuto /* S8 */ }

impl Engine {
    pub fn on_event(&mut self, ev: InputEvent) -> Vec<EditAction>;
    pub fn on_command(&mut self, cmd: Command) -> Vec<EditAction>;
}
```

Ejemplo de test que guía todo el desarrollo:

```rust
let mut e = Engine::new(test_profile());
type_str(&mut e, "la accion");
assert_eq!(e.on_event(InputEvent::Char(' ')),
           vec![Backspace(7), Insert("acción ".into())]);
```

## 5. Diccionario y lógica de tildes

**Índice de des-acentuación:** clave = palabra en minúsculas sin tildes → formas válidas con su frecuencia.

| Escrito    | Clave      | Formas válidas                     | Resultado                     |
|------------|------------|------------------------------------|-------------------------------|
| `accion`   | `accion`   | `acción`                           | **Autocorrige** (unívoca, la escrita no existe) |
| `esta`     | `esta`     | `esta`, `está`, `ésta`*            | **No toca** (ambigua) → atajo cicla |
| `publico`  | `publico`  | `público`, `publico`, `publicó`    | **No toca** → atajo cicla por frecuencia |
| `que` tras `¿` | `que`  | `que`, `qué`                       | **Regla de contexto** → `qué` |
| `camion`   | `camion`   | `camión`                           | **Autocorrige**               |

Reglas:
- Se respeta la capitalización: `Accion → Acción`, `ACCION → ACCIÓN`.
- Clasificación por palabra: `Unívoca` (auto) · `Ambigua` (manual/contexto) · `Desconocida` (candidata a diccionario personal).
- Contexto v1: interrogativos/exclamativos tras `¿`/`¡` (`qué, cómo, cuándo, dónde, quién, cuál, cuánto`).
- Contexto v2 (Fase 3): bigramas aprendidos del usuario con umbral de confianza.

**Fuentes (a verificar licencias en el Slice 2):**
- Diccionarios Hunspell del proyecto RLA-ES (LibreOffice), variantes de Latinoamérica (incl. `es_DO`, `es_MX`, genérico). Tri-licencia GPL/LGPL/MPL.
- Lista de frecuencias de palabras en español (p. ej. derivadas de subtítulos/corpus abiertos) para desempatar.
- Crate `spellbook` (compatible con Hunspell, en Rust) o expansión de afijos en build time → índice compacto con el crate `fst`.

**Capas en tiempo de ejecución:** `base (fst, solo lectura)` → `personal (SQLite)` → `excepciones del usuario (nunca corregir X)`. La capa más específica gana.

### 5.1 Implementación real (S2)

- **Léxico:** RLA-ES v2.9 variante `es`, bajo licencia MPL. `esgram-dict fetch` lo descarga con SHA-256 fijado en `data/es-419/SOURCES.toml`. Un expansor propio de afijos (`dict-tools/src/hunspell.rs`) genera 719.192 formas únicas de 71.196 raíces; `spellbook` lo verifica como dev-dependency (0 rechazadas en una muestra de 10.275).
- **Frecuencias:** FrequencyWords (CC-BY-SA-4.0). Solo aportan el **rango** de cada forma; la validez la decide únicamente el léxico, porque los subtítulos tienen errores sin tilde.
- **Índice `.esgdict`** (`dictionary/src/esgdict.rs`): `fst::Map` de clave sin tildes → formas. Una sola forma igual a la clave se guarda dentro del propio valor del fst; el resto, en un blob. 627.653 claves, 8,57 MB, build determinista. Va **junto al `.exe`**, nunca dentro del binario (licencias distintas).
- **Política de `lookup`:** (1) lo escrito ya es válido → `Correct`, no se toca; (2) un nombre propio (`Dificil`) solo compite con la minúscula si el usuario lo capitalizó, y si es la única forma se conserva (`mexico` → `México`); (3) se descartan candidatos sin frecuencia o más de 50 veces menos frecuentes que el mejor (rango Zipf); (4) un único candidato → `Unambiguous`, varios → `Ambiguous`.
- **Rendimiento medido:** carga 6,7 ms; `lookup` ≈ 1 µs.
- **Limitación conocida (resolver en S3):** formas válidas pero raras que casi siempre se quieren con tilde (`pagina`, `numero`, `musica`, `ultimo`, `publico`, `ademas`, `jamas`...) no se corrigen. Otras son ambigüedades reales (`mas`, `solo`, `aun`, `mama`, `papa`). Están fijadas en `golden.tsv` para que S3 las cambie de forma consciente.

### 5.2 Excepciones, contexto y ciclado (S3)

- **Excepciones curadas** (`data/es-419/overrides.tsv`, `dictionary/src/overrides.rs`): `escrito TAB regla TAB formas`. `auto` corrige aunque lo escrito sea válido (`pagina` → `página`); `ciclo` solo ordena el atajo y nunca autocorrige (`publico`, `mama`, `mas`, `solo`...); `nunca` fuerza no tocar (`guion`). Se aplican en `lookup`, **no** en el builder: no cambian el formato `.esgdict` y comparten tipo con las capas aprendidas de S11–S13 (`Overrides::layered`: la primera capa gana; orden futuro: usuario > aprendido > curado > base).
- **Criterio para `auto`** (las cuatro): ambas formas válidas; la acentuada ≥ 5× más frecuente; la sin tilde es de un verbo raro o arcaica; nadie la usa en una frase cotidiana. Si falla alguna: `ciclo` o nada. Un test (`tests/overrides.rs`) exige que cada forma curada exista en el léxico y avisa de entradas redundantes.
- **Contexto `¿`** (`engine/src/context.rs`, lógica pura): solo dentro de una pregunta abierta con `¿` y hasta la primera palabra que no sea enlace (`por de a desde hasta...`) o interrogativo. Corrige `que como cuando donde quien cual cuanto...` y `porque` → `por qué`; además `esta/estas` → `está/estás` si cierran la pregunta justo tras el interrogativo. **`¡` no corrige** (`¡Que bueno!` es correcto). Sin `¿` conocido no se toca nada; `Reset`, Enter o borrar el `¿` olvidan la apertura.
- **Ciclado** (`Command::CorrectOrCycleLast`): el motor recuerda la última palabra cerrada (`LastWord`: lo escrito, lo mostrado y la cola de delimitadores) y la reemplaza por la siguiente forma del ciclo, donde lo escrito siempre cierra la vuelta (`publico → público → publicó → publico`). Una autocorrección también cicla: el primer atajo la deshace. La palabra en curso es la última, sin cola. Si no hay alternativas, no hace nada. Todo `Reset` lo expira. `Origin::{Typed, Auto, Context, Cycled}` deja listo el deshacer de S5.
- **Enter:** el motor no corrige en Enter y olvida lo escrito (en un chat el mensaje ya se envió y no se puede editar con seguridad).
- **Limitación conocida:** `¿Dónde esta el número?` deja `esta` sin tilde: solo se corrige al cerrar la pregunta justo tras el interrogativo. Resolverlo bien requiere bigramas (S13).

## 6. Signos ¿? y ¡! (S4)

Dos opciones independientes en `EngineConfig` (ambas **apagadas** en `Engine::new`; la app activará `retro_open` por defecto y `auto_close` como opción):

1. **Autocierre (`auto_close`):** al escribir `¿`/`¡` se emite `[Insert("?"), CursorLeft(1)]` y el cierre queda en una pila `ahead`. Al escribir `?` con un `?` encima de la pila se corrige la palabra como siempre y se añade `Delete(1)` (saltar en vez de duplicar). Borrar con Retroceso el signo de apertura emite `Delete(1)` para quitar su cierre. Solo se autocierra si el carácter anterior es conocido y no es letra (el primer `¿` tras un clic no se autocierra). `Reset`/`Enter` vacían la pila: limitación conocida (`¿hola{reset}?` deja `¿hola?|?`).
2. **Apertura retroactiva (`retro_open`):** al escribir `?`/`!` sin apertura en la oración, se reescribe la oración con `¿`/`¡` delante (`Backspace(n)` + `Insert(...)`), aplicando de paso el contexto de S3 (`como estas?` → `¿cómo estás?`; con `!` solo se inserta `¡`, sin tildes).

**La línea (`line.rs`):** única fuente de verdad del texto reciente (`Seg::Word{typed, shown, origin}` y `Seg::Punct`). Invariante probada: `line.render() + word` coincide con la pantalla desde el último inicio confiable. `Enter` y `ResetAtStart` dejan un inicio confiable; `Reset` (clic, foco) no. Tope de 512 caracteres (se pierde la confianza en el inicio).

**Cuándo NO actúa la apertura retroactiva** (principio: ante la duda, nada): palabra en curso vacía (`??`, `¿?`, `x.com/?`); oración que ya tiene `¿`/`¡`; inicio de oración desconocido; la oración contiene algo que no sea letras, dígitos, espacios y comas (URLs, comillas, paréntesis, `@`, `:` pegado como en `10:30`); una sola palabra que no sea interrogativa (`jaja?`, `gracias!`); más de 160 caracteres; con `!` y coma. Con coma, el `¿` va tras la última coma solo si ahí empieza un interrogativo (`hola, ¿cómo estás?`, pero `que hiciste ayer, Juan?` no se toca). Palabras ciclado a mano (`Origin::Cycled`) nunca se vuelven a tocar.

**Inicio de oración:** `. ` (un solo punto; no `...` ni abreviaturas conocidas o mayúscula+≤3 letras), `: ` , o `? `/`! ` seguido de mayúscula; si no hay límite, el inicio de la línea si es confiable.

**Pantalla simulada:** `esgram_engine::sim::Screen` (oculto en docs) aplica las 4 `EditAction` con cursor `|`; lo comparten los tests unitarios y `tests/frases.rs`, que lee `frases.tsv`, `frases_retro.tsv`, `frases_autocierre.tsv` y `frases_ambas.tsv`.

**Para Windows (S7):** `CursorLeft(n)`/`Delete(n)` = n pares VK_LEFT/VK_DELETE en un solo `SendInput` con marca `dwExtraInfo`; soltar Shift antes. Una reescritura de 160 caracteres son ~640 eventos: medir parpadeo en Electron. Apps donde el autocierre puede romperse: Excel, terminales, editores con autopares, Word (autocorrección propia) → sugerir excluirlas. `last_edit()` guarda `before/after` para deshacer (S5).

## 7. Integración con Windows (platform-win)

| Necesidad | API | Notas / trampas |
|---|---|---|
| Leer teclas en cualquier app | `SetWindowsHookExW(WH_KEYBOARD_LL)` | Requiere bucle de mensajes en el hilo del hook; el callback debe ser rapidísimo (procesar en otro hilo vía canal). |
| Tecla → carácter | `ToUnicodeEx` con flag `0x4` | **Trampa clásica:** sin el flag 0x4 se rompen las teclas muertas (´ + a = á) del teclado latinoamericano. El flag existe desde Win10 1607. |
| Escribir correcciones | `SendInput` con `KEYEVENTF_UNICODE` | Marcar/ignorar nuestros propios eventos (`LLKHF_INJECTED` + `dwExtraInfo` propio). |
| App en primer plano | `GetForegroundWindow` → PID → `QueryFullProcessImageNameW` | Para la lista de exclusión por `.exe`. |
| Campos de contraseña | UI Automation `IsPassword` | Nunca corregir ni registrar nada ahí. |
| Atajos globales | `RegisterHotKey` o el mismo hook | **Evitar `Ctrl+Alt+letra`**: en teclados en español `Ctrl+Alt = AltGr` (`AltGr+Q = @`). |
| Apps elevadas (admin) | — | UIPI impide inyectar en ventanas con más privilegios. Se documenta; no se corrige allí. |

Invalidación del buffer (`InputEvent::Reset`): clic de mouse (hook `WH_MOUSE_LL`), flechas, Inicio/Fin, RePág/AvPág, `Ctrl+cualquier cosa`, cambio de ventana en primer plano.

**Atajos por defecto propuestos** (todos configurables):
- `Ctrl+Shift+Espacio` — corregir/ciclar formas de la última palabra (`esta → está → esta`).
- `Retroceso` inmediatamente después de una autocorrección — la deshace (como Word).
- `Ctrl+Shift+Retroceso` — deshacer la última corrección explícitamente.
- `Ctrl+Shift+F9` — activar/desactivar la corrección automática.

**Exclusiones por defecto:** terminales (`WindowsTerminal.exe`, `cmd.exe`, `powershell.exe`, `pwsh.exe`), gestores de contraseñas, y una lista editable. Los editores de código (VS Code, JetBrains) quedan a decisión del usuario.

## 8. Aprendizaje (sin IA)

Señales que se registran (solo palabras, nunca frases):

| Señal | Efecto |
|---|---|
| Corrección aceptada (no deshecha en N s) | +confianza para esa corrección |
| Corrección deshecha | −confianza; 2 veces → excepción "no corregir X" |
| Palabra desconocida escrita ≥ N veces sin cambios | Propuesta al diccionario personal (auto o con confirmación) |
| Forma elegida al ciclar una ambigua + palabra vecina | Bigrama de contexto para esa ambigüedad |

## 9. UI

**Decidido (S0): Tauri 2** — UI web sin framework (HTML/JS en `app/ui/`), bandeja nativa (`tray-icon` de Tauri), bundler MSI incluido. El CLI de Tauri se instala con `npm install` dentro de `app/`.
- **MVP:** bandeja del sistema + `config.toml` en `%APPDATA%\esgram\`.
- **v1:** ventana de configuración completa.

## 10. Futuro: conector de IA (por lotes, no en vivo)

`trait DictionarySource` permite importar "paquetes de diccionario". Un conector de IA sería una fuente más: recibe la lista de palabras personales/desconocidas + un nicho (médico, legal, tecnología...), devuelve una **propuesta de cambios** (altas, bajas, formas preferidas) que el usuario revisa y aprueba. Proveedor intercambiable, uso esporádico, nunca texto escrito.

## 11. Riesgos principales

| Riesgo | Mitigación |
|---|---|
| Buffer desincronizado con el texto real (autocompletado de la app, clics) | Invalidar agresivamente; solo actuar sobre la palabra recién escrita. |
| Antivirus marca el hook como keylogger | Firmar el binario (más adelante), código abierto/documentado, nada de red en la v1. |
| Juegos con anti-cheat | Exclusión por defecto en pantalla completa (opcional) y lista de exclusión. |
| Latencia perceptible al escribir | El callback del hook solo encola; presupuesto < 1 ms por tecla; benchmarks en el Slice 2. |
| Corrección en apps que ya corrigen (Word) | Exclusión sugerida en el primer arranque. |
