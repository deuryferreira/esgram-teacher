# Cambios

Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/).

## [1.1.1] — 2026-12-13

### Cambiado
- Arreglo: el `¿`/`¡` ahora también cierra solo cuando ya hay texto en la línea y pulsaste con el ratón o las flechas (antes el primer `¿` tras un clic no insertaba el `?`). Solo se omite si justo antes tecleaste una letra (`hola¿`).
- `espana` → `España`: la regla de la `ñ` también corrige nombres propios frecuentes. Las sugerencias a dos errores (solo con el atajo) ahora cubren cualquier tipo de error y se ordenan por distancia y frecuencia.
- Más tildes: unas 50 formas nuevas con corrección segura (futuros como `llamare` → `llamaré`, imperativos con pronombre como `dejame` → `déjame`, `tenia`, `sera`, `ojala`, `unicamente`…) y 6 más que solo ofrece el atajo (`ingles`, `seria`…).
- Tilde diacrítica con reglas fijas: `para el,` → `para él,`, `nada mas` → `nada más`, `me de` → `me dé`, `yo se` → `yo sé`, `eres tu` → `eres tú`. Solo con la puntuación pegada (`, ; : ? !`) o con una palabra anterior que no deja duda; si lo deshaces, ESGRAM lo aprende.
## [1.1.0] — 2026-12-12

### Cambiado
- El instalador actualiza por encima de una versión anterior: cierra ESGRAM (y la ventana de configuración) si están abiertos y vuelve a abrir ESGRAM al terminar. La versión se ve en la bandeja (tooltip y menú), en el título y la barra lateral de la ventana de configuración, y en «Acerca de».
- La animación de la píldora es más ligera: sin zoom, ~780 ms, ~30 fps, y no se redibuja mientras está quieta (10–12 fotogramas por efecto en vez de ~60). `ESGRAM_FX_TRACE=1` registra sus medidas en `%TEMP%\esgram-fx-trace.log`.
- Arreglo: ESGRAM ya no se pausa solo («El sistema tardó en responder») al teclear rápido mientras escribe una corrección larga; la inyección marca latido al watchdog.
- Paquetes de diccionario (`.esgpack`): importa o exporta listas de palabras por tema desde la pestaña Diccionario; se suman sin pisar lo tuyo (`docs/PAQUETES.md`).
- Errores de tecleo por defecto en `suggest` (sugerencias con el atajo) y nuevo modo `ask`: la píldora pregunta «¿corregir?» o «¿aprender?» y se contesta con los atajos de siempre (o con el ratón si activas `[effects] clickable`). Preguntas espaciadas para no cansar.
- Errores de tecleo también en inglés (solo de teclado; 99,2 % de precisión en la evaluación) y sugerencias de dos errores en palabras largas.
- Errores de tecleo: 63 entradas curadas, con palabras pegadas que se separan (`aveces` → `a veces`, `porfavor` → `por favor`, `atravez` → `a través`) y typos de 3 letras (`cno` → `con`).
- Lo que aprendes en errores de tecleo: si aceptas o eliges con el atajo la misma corrección 3 veces sin deshacerla, se aplica sola aunque el modo sea `suggest`; y si deshaces muchos typos automáticos, ESGRAM se vuelve más exigente (y menos si casi nunca deshaces).
- Una palabra con `ñ` escrita con `n` se corrige sola, sin activar el modo de typos: `manana` → `mañana`, `senor` → `señor`, `espanol`, `companero`, `anos` → `años`. Si hay dos opciones (`diseno`: diseño/diseñó) se ofrece por el ciclo.
- Errores de tecleo: confusiones de ortografía del español (b/v, c/s/z, g/j, h muda, ll/y, qu/k, rr, x/s); precisión medida 99,4 %, cobertura 77 %.
- Errores de tecleo: ahora también se corrigen palabras con tilde si la forma final conserva las tildes escritas (`aumenntó` → `aumentó`); cobertura medida 59,5 % → 69,2 % con precisión 99,4 % (modo `[typos] mode = "auto"`).
- Nuevo `[effects] motion` (`light`, `full`, `static`) y `fps`; en escritorio remoto o con ahorro de batería el efecto solo funde.
- Evaluador de typos v2 (por clase de error y longitud, palabras con tilde y 224 palabras válidas que no deben tocarse); `firmware` y `chamos` dejan de «corregirse».

## [1.0.0] — pendiente de publicar

Primera versión completa, en español (es-419) y con perfil de inglés (en-US).

### Añadido
- Autocorrección de tildes en cualquier aplicación con un diccionario local de 600 000+ claves (RLA-ES), respetando mayúsculas.
- Ambigüedades y contexto: formas por ciclo (`esta → está`), interrogativos tras `¿`, lista curada de casos.
- Signos `¿?` y `¡!`: apertura retroactiva y cierre automático opcional.
- Atajos globales configurables: corregir/ciclar, deshacer y activar/desactivar; `Retroceso` deshace una autocorrección.
- Lista de aplicaciones excluidas, campos de contraseña ignorados y efecto visual junto al cursor.
- Aprendizaje local (SQLite): excepciones por deshacer, palabras propias, orden al ciclar y contexto por la palabra anterior.
- Nombres propios y apellidos (lista curada de Wikidata y `nombres.txt` propio).
- Errores de tecleo opcionales (`off`, `suggest` o `auto`) con reglas estrictas.
- Programa residente con icono en la bandeja, recarga de la configuración en caliente, iniciar con Windows y menú «Reiniciar».
- Ventana de configuración (Tauri 2): General, Atajos, Aplicaciones, Aprendizaje, Diccionario y Estadísticas.
- Perfil en-US: contracciones sin apóstrofo, `i` → `I`, mayúsculas de días y meses; diccionario SCOWL, aprendizaje propio (`learn-en-US.db`), selector de idioma en Configuración, idioma distinto por aplicación (`[languages]`), cambio de idioma sin reiniciar, detección opcional del idioma por oración, cambio manual desde la bandeja y componente opcional en el instalador.
- Instalador por usuario sin administrador (Inno Setup) con `esgram --quit`, casilla de inicio automático y `scripts\release.ps1` reproducible (hash fijado del diccionario).

### Notas
- El instalador no está firmado (SmartScreen avisará).
- Otros idiomas y detección de idioma por aplicación o frase: fases posteriores. Conector de IA opcional por lotes: fase posterior.
