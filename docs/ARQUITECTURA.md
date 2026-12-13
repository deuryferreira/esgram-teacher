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

1. **Autocierre (`auto_close`):** al escribir `¿`/`¡` se emite `[Insert("?"), CursorLeft(1)]` y el cierre queda en una pila `ahead`. Al escribir `?` con un `?` encima de la pila se corrige la palabra como siempre y se añade `Delete(1)` (saltar en vez de duplicar). Borrar con Retroceso el signo de apertura emite `Delete(1)` para quitar su cierre. Se autocierra salvo que se sepa que justo antes hay una letra tecleada (`hola¿`); tras un clic o una flecha, con texto ya escrito en la línea, el `¿` sí se autocierra. `Reset`/`Enter` vacían la pila: limitación conocida (`¿hola{reset}?` deja `¿hola?|?`).
2. **Apertura retroactiva (`retro_open`):** al escribir `?`/`!` sin apertura en la oración, se reescribe la oración con `¿`/`¡` delante (`Backspace(n)` + `Insert(...)`), aplicando de paso el contexto de S3 (`como estas?` → `¿cómo estás?`; con `!` solo se inserta `¡`, sin tildes).

**La línea (`line.rs`):** única fuente de verdad del texto reciente (`Seg::Word{typed, shown, origin}` y `Seg::Punct`). Invariante probada: `line.render() + word` coincide con la pantalla desde el último inicio confiable. `Enter` y `ResetAtStart` dejan un inicio confiable; `Reset` (clic, foco) no. Tope de 512 caracteres (se pierde la confianza en el inicio).

**Cuándo NO actúa la apertura retroactiva** (principio: ante la duda, nada): palabra en curso vacía (`??`, `¿?`, `x.com/?`); oración que ya tiene `¿`/`¡`; inicio de oración desconocido; la oración contiene algo que no sea letras, dígitos, espacios y comas (URLs, comillas, paréntesis, `@`, `:` pegado como en `10:30`); una sola palabra que no sea interrogativa (`jaja?`, `gracias!`); más de 160 caracteres; con `!` y coma. Con coma, el `¿` va tras la última coma solo si ahí empieza un interrogativo (`hola, ¿cómo estás?`, pero `que hiciste ayer, Juan?` no se toca). Palabras ciclado a mano (`Origin::Cycled`) nunca se vuelven a tocar.

**Inicio de oración:** `. ` (un solo punto; no `...` ni abreviaturas conocidas o mayúscula+≤3 letras), `: ` , o `? `/`! ` seguido de mayúscula; si no hay límite, el inicio de la línea si es confiable.

**Pantalla simulada:** `esgram_engine::sim::Screen` (oculto en docs) aplica las 4 `EditAction` con cursor `|`; lo comparten los tests unitarios y `tests/frases.rs`, que lee `frases.tsv`, `frases_retro.tsv`, `frases_autocierre.tsv` y `frases_ambas.tsv`.

**Para Windows (S7):** `CursorLeft(n)`/`Delete(n)` = n pares VK_LEFT/VK_DELETE en un solo `SendInput` con marca `dwExtraInfo`; soltar Shift antes. Una reescritura de 160 caracteres son ~640 eventos: medir parpadeo en Electron. Apps donde el autocierre puede romperse: Excel, terminales, editores con autopares, Word (autocorrección propia) → sugerir excluirlas. `last_edit()` guarda `before/after` para deshacer (S5).

### 6.1 Deshacer (S5)

Un solo nivel: `undo: Option<Undo>` se toma al llegar cualquier tecla o comando, así que solo vale para la acción inmediatamente siguiente a la edición del motor (`last_edit()` expone el `Edit{before, after}`). Cada `Undo` guarda la línea que quedará tras deshacer.

- **`Command::UndoLast`:** `Backspace(len(after))` + `Insert(before)`; la palabra queda con `Origin::Undone`. En el autocierre emite `Delete(1)` (el `?` está a la derecha del cursor). Sin edición reciente no hace nada, y un segundo `UndoLast` tampoco (no hay rehacer).
- **Retroceso inmediato** tras una autocorrección, corrección de contexto o apertura retroactiva (`accion␣` → `acción␣` → Retroceso → `accion|`): el Retroceso del usuario ya borró el delimitador, así que el motor emite `Backspace(len(after)-1)` + `Insert(before sin delimitador)`; el espacio no se repone. El ciclado y el autocierre **no** se deshacen con Retroceso.
- **No volver a corregir:** `Origin::Undone` se respeta en la apertura retroactiva, y `protected` evita que la palabra retomada con Retroceso (`accion␣` → Retroceso×2 → `n`) se autocorrija otra vez al cerrarla igual. El atajo de ciclado sí puede volver a aplicarla.
- **Trampa:** tras deshacer con Retroceso la palabra se queda en la línea (no se "reanuda" como palabra en curso); si no, el siguiente espacio la corregiría de nuevo.
- **Pendiente (S11):** "corrección deshecha" será una señal de aprendizaje; exponer un evento `Undone(Edit)`.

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

### 7.1 Implementación del hook (S6)

`crates/platform-win`: lógica **pura** (`keys`, `mods`, `dead`, `translate`, `echo`; probada sin Windows) y FFI fina (`ffi/`, con `windows-sys`). Un hilo instala `WH_KEYBOARD_LL`, `WH_MOUSE_LL` y `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` y bombea mensajes; los callbacks solo encolan un `RawEvent` (canal sin límite) y siempre llaman a `CallNextHookEx` (solo lectura). `InputHook::recv()` traduce en el hilo consumidor.

- **Teclas muertas:** `ToUnicodeEx` se llama **una vez por pulsación y siempre con flag 0x4**, así el sistema no consume la tecla muerta de la app destino. Con ese flag Windows no compone, por lo que la composición (`´`+`a`=`á`) es nuestra (`dead::compose`). Un Shift entre la muerta y la letra no la cancela (`´`, Shift+a = `Á`).
- **AltGr:** llega como Ctrl falso + Alt derecho; atajo = Ctrl XOR Alt (más Win), así AltGr+Q sigue dando `@`.
- **Qué resetea:** atajos, Tab, Esc, navegación, teclas sin carácter, clic de mouse, cambio de foco (que además resincroniza modificadores por si se perdió un keyup) y eventos inyectados por otros programas. Eventos con `dwExtraInfo == ESGRAM_EXTRA_INFO` (los de S7) se ignoran por completo.
- **Demo:** `cargo run -p esgram-platform-win --bin esgram-hook-demo` (registrador solo local, no escribe a disco).
- **Pendiente de verificar a mano** (no automatizable): `´´` (qué hace Windows), AltGr, US-Internacional (`'`+`a`), apps elevadas (UIPI), 10 min de uso y Win+L.

### 7.2 Ejecutor (S7): `esgram-live`

**Carrera crítica:** el hook ve el delimitador *antes* de que la app lo procese, y un `SendInput` desde otro hilo no tiene orden garantizado respecto a la tecla real. Solución: con el gate activo, el hook **se traga** las teclas candidatas (espacio, Retroceso, dígitos, puntuación; nunca letras, Enter, Tab, navegación; nunca con Ctrl solo/Alt solo/Win) y el consumidor las **reproduce siempre**.

- **Plegado:** si la corrección termina en el delimitador (`[Backspace(k), Insert("acción ")]`), se escribe sin él y luego se reproduce la tecla real (`soltar modificadores → ediciones → restaurar → tecla`). Sin plegado (Retroceso que deshace, autocierre) la tecla va primero, como asume el motor.
- **Ráfagas:** `INFLIGHT` cuenta eventos pendientes; mientras sea > 0 el hook retiene todo (incluidos key-up y modificadores) y se reproduce en orden.
- **Invariantes:** (1) una tecla suprimida se reproduce siempre, aunque el plan falle; (2) si un evento no suprimido produce acciones, no se inyecta nada y se hace `Reset`.
- **Seguridad:** watchdog en el callback (250 ms con trabajo pendiente → gate apagado y el teclado pasa), `ACTIVE` apagado por defecto, Ctrl+C lo apaga al instante, ventanas elevadas (UIPI) nunca se suprimen, nunca se llama a `SendInput` desde el hilo del hook (interbloqueo).
- **Conteo:** el motor solo recibe caracteres BMP precompuestos (`plan::sanitize`); n caracteres = n teclas Retroceso. `Insert` va como unidades UTF-16 con `KEYEVENTF_UNICODE`; todo marcado con `ESGRAM_EXTRA_INFO`.
- **Pureza:** `gate.rs` (decisión) y `plan.rs` (planificador `EditAction → InputDesc`, probado contra el simulador de pantalla); la FFI solo ejecuta.
- **Uso:** `cargo run --release -p esgram-platform-win --bin esgram-live`; Ctrl+Shift+F9 activa/desactiva.
- **Limitación:** un clic durante una ráfaga puede reordenarse respecto a teclas retenidas (el motor recibe `Reset` igualmente).

### 7.3 Atajos globales (S8)

- **Quién decide:** solo el hook (`gate::decide` con `hotkeys::find`, modificadores por `GetAsyncKeyState`). Marca la `RawKey` con `swallow: Fire/Repeat/Release`; el traductor la ignora (sin `Reset`) y el consumidor nunca la reproduce.
- **Qué se traga:** la tecla principal (down, autorepeat y up). Ctrl y Shift pasan; el plan los suelta y restaura, con tecla máscara `0xE8` para que Ctrl+Shift no cambie la distribución.
- **Por defecto:** `Ctrl+Shift+Espacio` corregir/ciclar, `Ctrl+Shift+Retroceso` deshacer, `Ctrl+Shift+F9` interruptor de la autocorrección. `Hotkey::new` rechaza Ctrl+Alt (AltGr), modificadores como tecla y combinaciones sin modificador. Tabla en `TABLE` (atómicos, sin bloqueos); configurable en S10.
- **Dos interruptores:** `ACTIVE` (autocorrección: retener delimitadores) y `HOTKEYS` (atajos). Los atajos funcionan con la autocorrección apagada; `Engine::set_auto(false)` mantiene la `Line` sincronizada para que ciclar/deshacer sigan funcionando. Ctrl+C y el watchdog apagan ambos.
- **Sin nada que hacer:** la tecla se traga igual (Ctrl+Retroceso borraría una palabra). Ventana elevada (UIPI): el atajo pasa intacto. Tecla muerta pendiente: se traga y no se actúa.

### 7.4 Exclusiones y campos de contraseña (S9)

- **Ante la duda, excluido.** `EXCLUDED` empieza en `true`, se vuelve a `true` en cada cambio de ventana, de foco de elemento (`EVENT_OBJECT_FOCUS`), clic o Tab, y solo el hilo `uia-worker` lo baja cuando la evaluación vigente (`GEN`) termina bien. Si UI Automation no está disponible, se excluye todo.
- **El callback del hook no hace COM:** solo atómicos y `unpark`. El hilo auxiliar mira el `.exe` en primer plano (lista `exclusions::ExclusionList`, 15 nombres por defecto: terminales, `mstsc`, gestores de contraseñas), `IUIAutomationElement::CurrentIsPassword` (timeouts de 300 ms; el elemento debe ser del mismo proceso) y el respaldo `ES_PASSWORD` de controles Edit clásicos.
- **Excluido:** no se retienen teclas (salvo para no desordenar una ráfaga anterior), el motor solo recibe `Reset` (nunca un carácter), `Ctrl+Shift+Espacio/Retroceso` pasan intactos a la app y solo `Ctrl+Shift+F9` sigue funcionando. `--verbose` no imprime teclas de ventanas excluidas.
- **Pendiente (S10):** lista configurable en `config.toml`, exclusión por título, UWP (`ApplicationFrameHost.exe`).

### 7.5 Programa residente y configuración (S10)

- **Binario `esgram`** (`crates/desktop`, sin consola): hilo principal = ventana oculta + bandeja (`Shell_NotifyIconW` a mano, globos para avisos, iconos dibujados en código: verde activo, gris pausado, ámbar excluido, rojo error); hilo `runner` = dueño de `InputHook` y `Engine`; hilo del hook como siempre. Bandeja → runner por canal (`Control`) + `wake()`; runner → bandeja por `PostMessageW` (`WM_NOTICE`, `WM_DIED`). La lógica compartida con `esgram-live` (consola) está en `platform-win::runner`.
- **`%APPDATA%\esgram\config.toml`** (`platform-win::config`, puro): se crea con una plantilla comentada si no existe; `deny_unknown_fields` + `version`; atajos como texto (`"Ctrl+Shift+Space"`, también en español), sin Ctrl+Alt ni duplicados; `[exclusions] apps/remove` sobre las de fábrica. **Recarga:** sondeo de fecha+tamaño cada 1 s, solo se lee cuando dos lecturas seguidas coinciden. **Config inválida:** se conserva la anterior, globo con la línea del error y icono rojo 5 s; el teclado nunca se ve afectado.
- **En caliente:** atajos, exclusiones y `retro_open`/`auto_close`. `autocorrect` solo cuenta al iniciar (el interruptor de la bandeja vale para la sesión). Un cambio de `dictionary` pide reiniciar.
- **Inicio con Windows:** valor `ESGRAM` en `HKCU\...\Run` con la ruta del exe entre comillas; al desactivar solo se borra si apunta a este exe.
- **Instancia única** (mutex `Local\ESGRAM-instancia`), salida limpia (`disable_gate`, `Quit`, `join`) y `panic::set_hook` que apaga el gate. **Diccionario:** config → junto al exe → `%APPDATA%\esgram` → `data/build` hacia arriba (desarrollo).
- **Ventana de ajustes (S15):** Tauri (`app/`, binario `esgram-settings`) es otro proceso; el archivo `config.toml` es el contrato y el residente lo recarga solo.
  - Edición: `platform-win::config_edit` aplica un parche (ruta + valor, lista blanca) con `toml_edit`, conserva comentarios y valida con `config::parse`. Escritura atómica (`.tmp` + renombrar) y control de conflicto por `stamp` (fecha y tamaño). Si el archivo es inválido, la UI queda en solo lectura con «Abrir en el editor», «Reintentar» y «Restaurar de fábrica» (copia `.bak`).
  - Datos: lo aprendido y las estadísticas se leen/borran con `esgram-store` (se abre por comando y se cierra; el residente se entera por `data_version`, ≤ 30 s). `nombres.txt` se valida con `Names::parse_user`. Las apps abiertas salen de `EnumWindows` (`platform-win::open_apps`). El aviso «no está en ejecución» mira el mutex `Local\ESGRAM-instancia`.
  - Seguridad: CSP sin `unsafe-inline`, sin plugins `fs`/`shell`/`http`, sin red; la UI nunca pasa rutas (los comandos usan rutas fijas) y no usa `innerHTML`. `esgram-settings.exe` está en las exclusiones de fábrica.
  - Abrir: menú «Configuración…» de la bandeja (trae al frente la ventana si ya existe; si falta el exe, abre `config.toml`).
  - Compilar: `cd app; npm install; npx tauri build --no-bundle` (deja `esgram-settings.exe` junto a `esgram.exe`); desarrollo con `npx tauri dev`. El MSI llega en S16.

## 8. Aprendizaje (sin IA)

Señales que se registran (solo palabras, nunca frases):

| Señal | Efecto |
|---|---|
| Corrección aceptada (no deshecha en N s) | +confianza para esa corrección |
| Corrección deshecha | −confianza; 2 veces → excepción "no corregir X" |
| Palabra desconocida escrita ≥ N veces sin cambios | Propuesta al diccionario personal (auto o con confirmación) |
| Forma elegida al ciclar una ambigua + palabra vecina | Bigrama de contexto para esa ambigüedad |

### 8.1 Almacén local (S11)

Solo se **registra**; usar las señales para decidir es S12.

- **Dónde:** `%APPDATA%\esgram\learn.db` (SQLite, WAL). No se crea hasta que haya algo que guardar. `[privacy] learn = false` lo apaga en caliente.
- **Qué se guarda:** `corrections(typed, fixed, kind, accepted, undone, last_ts)` y `unknown_words(word, count, first_ts, last_ts)`. Fechas en **días**, no en segundos. Nunca frases, ni palabras sueltas con dígitos, `@`, `.`, `/`.
- **Filtro** (`esgram_store::normalize`, en el propio store): solo letras, 2–30 caracteres (desconocidas ≥ 3), minúscula/Capitalizada/MAYÚSCULA (las mezclas `aBcD` parecen contraseñas), al menos una vocal, sin 3 letras iguales seguidas; `typed ≠ fixed`.
- **Señales** (`esgram_engine::Signal`): `CorrectionKept`, `CorrectionUndone`, `UnknownWord`. «Aceptada» = no deshecha antes de la siguiente tecla o comando. Rechazar con el atajo de ciclar cuenta como deshecha. Las correcciones de la apertura retroactiva no se registran todavía.
- **Cuarentena:** `platform-win::learn::Quarantine` retiene cada señal 1,5 s; si el campo resulta excluido o de contraseña (UIA tarda ~300 ms) se descarta todo. En campos excluidos el motor ni siquiera ve las teclas.
- **Escritura:** hilo `esgram-learn` con canal acotado (1024) y lotes (64 registros o 2 s); con la cola llena se descartan señales, nunca se bloquea el hook. Cierre limpio al salir.
- **Robustez:** `quick_check` al abrir; si falla, el archivo pasa a `learn.db.corrupt` y se crea uno nuevo. Versión de esquema mayor que la propia → no se toca. Tope de 20 000 filas por tabla y purga de desconocidas únicas con más de 180 días.
- **Borrar:** menú de la bandeja «Borrar lo aprendido…» o `esgram-cli clear`. Ver: `esgram-cli stats`.

### 8.2b Nombres propios y apellidos (S12.5)

Capa `esgram_dictionary::Names` (no reutiliza `Overrides`: aquí hay mayúsculas y «respetar»).

- **Lista curada** `data/es-419/nombres.tsv` (`clave<TAB>forma<TAB>auto|ciclo`, ~900 entradas, embebida): sale de Wikidata (CC0) con `esgram-dict names-fetch` (manual, con red; snapshot en `data/es-419/names/wikidata.tsv`) y `esgram-dict names` (determinista, sin red; añade `names/extra.tsv`). `ciclo` si la forma sin tilde también existe como nombre (`Oscar`/`Óscar`).
- **Seguridad** (`Dictionary::name_fix`): solo autocorrige si la entrada es `auto`, lo escrito empieza en mayúscula y sin tildes, y la minúscula sin tilde **no** es palabra válida (`Tomas`, `Lucia` son verbos: solo ciclo). `jose` en minúscula no se capitaliza solo. En el ciclo, el nombre sale primero. Un nombre de la lista no cuenta como `UnknownWord`.
- **Archivo del usuario** `%APPDATA%\esgram\nombres.txt` (se crea con plantilla): `Martínez`, `jose → José` o `Oscar` (sin tilde = respetar). Manda sobre todo (también sobre las excepciones de S12), se aplica aunque se teclee en minúscula, y **no emite señales** (nunca entra a `learn.db`). Se recarga como `config.toml` (cada ~2 s, `Control::SetNames`) y, si falla, un globo indica la línea. Menú de bandeja «Editar nombres…».
- **Precedencia:** contexto de oración > `nombres.txt` > (excepciones S12) > `overrides.tsv` > lista curada > léxico.

### 8.3 Usar lo aprendido (S12)

Las señales de §8.1 ahora **se usan**. El store calcula (`esgram_store::derive`, puro) un perfil a partir de los contadores; el motor lo consulta (`esgram_engine::profile::PersonalProfile`, inmutable, `Arc`). Con el perfil vacío el comportamiento es idéntico al anterior.

- **Excepción:** `undone ≥ exceptions_after (2)` en correcciones automáticas/de contexto **y** `undone > back + accepted/4`. `back` = veces que el usuario volvió a pedir esa forma con el atajo; así la excepción se apaga sola. Solo quita la **autocorrección** (también la de contexto `¿que`): el ciclo con el atajo sigue funcionando.
- **Palabra propia:** `count ≥ known_after (3)` y vista en ≥ `known_min_days (2)` días distintos. Deja de contarse como desconocida.
- **Orden al ciclar:** saldo (ciclos aceptados − rechazados) ≥ 2 → esa forma sale primero. Nunca autocorrige.
- **Flujo:** el hilo `esgram-learn` calcula el perfil al arrancar (solo si la base ya existe), tras cada lote, tras «Borrar», al cambiar umbrales y si otro proceso modifica la base (`PRAGMA data_version`, cada 30 s: así `esgram-cli olvidar` se aplica solo). Lo envía al runner con `Control::SetProfile`; el hook nunca espera al disco. Latencia total ≈ 4 s.
- **Config** `[learning]`: `apply`, `exceptions_after` (2..10), `known_after` (2..20), `known_min_days` (1..30), `personal_order`. `[privacy] learn` sigue controlando solo el registro.
- **Herramientas:** `esgram-cli aprendido` (qué aprendió) y `esgram-cli olvidar <palabra>`. La purga por tope de filas ya no borra primero las excepciones vivas.
- **No hecho (a propósito):** bigramas (S13), autocorregir por frecuencia, UI del diccionario personal (S15).

### 8.4 Contexto por bigramas (S13)

Aprende **qué forma quiere el usuario según la palabra de la izquierda** (`todo esta` → `está`).

- **Qué se guarda (privacidad):** solo para un conjunto cerrado de palabras (`Dictionary::is_context_word`: pares de tilde diacrítica + reglas `ciclo`) y solo si la vecina es una palabra frecuente del léxico (rango ≤ 3000), pegada por **un solo espacio**. Sin trigramas, sin frases, sin hora (solo el día); `normalize` se aplica de nuevo en el store.
- **Señal:** `Signal::ContextChoice{prev,typed,form,undone}` cuando se resuelve una forma elegida con el atajo (aceptada) o una autocorrección por contexto (deshecha). Escribir sin tilde no cuenta.
- **Esquema v2** (`bigrams(prev,typed,form,chosen,rejected,days,last_ts)`; migración 0→1→2 en transacción; un binario v1 vería `TooNew`). Purga: usos únicos de más de 90 días y tope de filas.
- **Umbrales (`derive`, puro):** orden si `chosen − rejected ≥ 2`; autocorrección solo con `chosen ≥ context_after (4)`, ≥ 2 días, ≥ 90 % de las elecciones del contexto y `rejected < 2` (dos deshacer la apagan; además, `FixKind::Context` alimenta las excepciones de S12).
- **Motor:** `PersonalProfile::{reorder_in_context, context_fix}`; el contexto manda sobre el orden personal. Todo en memoria, sin disco en el hook. Config `[learning] context_order|context_auto|context_after`. `esgram-cli aprendido` lista los contextos; `olvidar <palabra>` borra los bigramas donde aparece.
- **No hecho (a propósito):** contexto derecho (`esta bien`) → S13b (corrección hacia atrás); lista curada de contexto (`contexto.tsv`); trigramas.

### 8.5 Errores de tecleo (S14, opt-in)

`[typos] mode = "off" | "suggest" | "ask" | "auto"` (por defecto `suggest`).

- **Algoritmo** (`dictionary/src/typos.rs`): sin índices nuevos. Se generan las variantes a distancia 1 de la clave (sin tildes) —transposición, letra repetida o de más (vecina de teclado), sustitución por tecla vecina QWERTY-Latam (incluida `n↔ñ`) y letra omitida— y cada una se busca en el `fst` (<1 µs). Descartados: SymSpell (índice de borrados de decenas de MB y arranque más lento) y `fst::automaton::Levenshtein` (sin transposiciones, DFA por consulta).
- **Confianza (`auto`):** la palabra debe ser `Unknown`, solo letras, sin tildes tecleadas, en minúscula (o capitalizada solo al inicio de línea), no estar en `nombres`/palabras conocidas/lista «no tocar» (`data/es-419/typos_no_tocar.txt`) ni pegada a `. / : @ \ _`. Candidato único o ≥ 20× más frecuente que el segundo, rango ≤ 20 000 (≤ 5 000 con 4 letras); longitud mínima 4 (transposición, repetida), 5 (sustitución) y 6 (omisión, letra de más). Palabras de 3 letras solo desde `data/es-419/typos.tsv`. La forma final pasa por `lookup` (restaura tildes; si es ambigua, no se corrige).
- **Motor:** `FixKind::Typo` (código 4 en el store), `Origin::Auto`, se deshace como cualquier corrección y dos deshacer la apagan (S12). Si se corrige, no se emite `UnknownWord`. `suggest`: el texto no cambia; en `cycle_last`, si no hay alternativas y la palabra es desconocida, el atajo ofrece hasta 4 candidatos con reglas laxas (rango ≤ 50 000, alfabeto completo).
- **Evaluación** (`dictionary/tests/typos_eval.rs`, con el léxico real y 20 000 palabras frecuentes con typos sintéticos): precisión ≈ 99,4 %, cobertura ≈ 61 %. Fallan por ambigüedad real (`mejorr` → `mejor` desde `mejorar`) y se tocan unas 11 palabras frecuentes que RLA-ES no trae (nombres extranjeros). Las frases reales no cambian con `auto` (`frases_reales_con_typos_en_auto`).
- **No hecho:** distancia 2, corrección de gramática, `typo-eval` como herramienta aparte (el test hace su papel), medición de latencia en release.

### 7.6 Pausa al inyectar

Las apps con TSF (el Bloc de notas moderno) pierden o repiten caracteres con ráfagas largas de paquetes Unicode en un solo `SendInput`. Ahora cada pulsación va en su propio `SendInput` con una pausa corta (`[engine] inject_pace_ms`, 6 ms por defecto, 0 = ráfaga, máx. 20) y, antes de inyectar, espera 3× esa pausa a que la app procese la última tecla real. Con la cola atrasada el Bloc de notas resolvía los paquetes Unicode como la última tecla (`corazón corazón nnnnnnn` a la tercera corrección). Verificado en el Bloc de notas: el `nnnnnn` de S7 queda resuelto.

Además, al inyectar, las letras ASCII, los dígitos y el espacio salen como teclas reales (VK, con Shift según Bloq Mayús) y solo tildes y signos como paquetes Unicode: las ráfagas de paquetes en el Bloc de notas daban `¿cómo tttás?`. Verificado con la apertura retroactiva.

### 8.2 Efecto visual (S11.5)

Capa aparte: ESGRAM corrige inyectando teclas, así que el texto real no se anima; se dibuja una píldora en una ventana superpuesta (`WS_EX_LAYERED | TRANSPARENT | TOPMOST | NOACTIVATE`).

- **Eventos:** el runner emite `Effect{kind, from, to}` (`platform-win::effect`) tras una inyección correcta (`Replace` al corregir o ciclar, `Undo` al deshacer). Solo lleva **una palabra suelta** de ≤ 24 letras; oraciones, signos o números salen sin texto (cápsula de color). Nada se guarda ni se registra. No se emite en campos excluidos ni con `[effects] enabled = false`.
- **Hilo propio** (`desktop::fx`): canal acotado (8) con `try_send` + `PostMessage` de despertar, sin punteros. En reposo duerme en `GetMessageW` (0 % de CPU). Varios efectos seguidos se fusionan (`Timeline::retarget`).
- **Render:** sprite por software (SDF para píldora, sombra gaussiana y trazos; texto GDI en escala de grises como máscara alfa), alfa premultiplicado, `UpdateLayeredWindow`; cada fotograma remuestrea el sprite (escala, desplazamiento, opacidad). Ritmo con `DwmFlush`.
- **Animación** (`anim.rs`, pura): entrada ~160 ms (fundido, desliz 6 px, escala 0,92→1 con rebote leve), subrayado 90–310 ms, permanencia hasta 860 ms, salida 180 ms; «reducir animaciones» → solo fundido.
- **Posición:** cursor clásico (`GetGUIThreadInfo`), si no UI Automation `TextPattern2` en un hilo con plazo de 80 ms, si no el puntero. Se coloca encima del cursor (o debajo si no cabe) y dentro del monitor, con DPI por monitor (manifiesto PerMonitorV2).
- **Seguridad:** se vuelve a comprobar `is_excluded()` justo antes de pintar; sin efecto con pantalla completa/presentación.

## 9. UI

**Decidido (S0): Tauri 2 para la ventana de ajustes y el instalador** — UI web sin framework (HTML/JS en `app/ui/`), bundler MSI incluido. **Revisado (S10):** la bandeja y el corrector residente son el binario mínimo `esgram` (`crates/desktop`, §7.5); Tauri (`esgram-settings`) solo se abre desde la bandeja. El CLI de Tauri se instala con `npm install` dentro de `app/`.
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


**Mejoras de S11.5 (posición, salida y contador).**
- *Posición*: `caret_pick` (puro) valida cada rectángulo (tamaño, ≠ origen, dentro del marco de la ventana en primer plano y del monitor), guarda el último bueno por ventana (8 entradas, 4 s) y, si nada sirve, ancla a la ventana (el ratón solo si está sobre ella). Fuentes en orden barato → caro: cursor clásico, MSAA `OBJID_CARET` y UIA (rango vacío ⇒ borde derecho del carácter anterior; selección como último recurso), las dos últimas en el hilo `esgram-caret` con plazo y un flag «ocupado». `esgram-fx-demo --caret` imprime la fuente elegida.
- *Ráfagas*: un efecto sobre otro ya visible en la misma ventana reutiliza la posición (no consulta ni bloquea) y suma al contador `×N` (tope `×9+`).
- *Salida anticipada*: el runner marca (`effect::mark_typed`) las pulsaciones reales que escriben sin corregir; el hilo del efecto lo lee por fotograma y llama a `Timeline::dismiss` (mínimo 380 ms visible, salida de 140 ms). Sin canales ni `PostMessage` por tecla.
- No hecho (decisión): blur acrílico (exige DirectComposition), DirectWrite y sonido.
