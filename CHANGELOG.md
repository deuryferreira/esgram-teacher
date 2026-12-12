# Cambios

Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/).

## [1.0.0] — pendiente de publicar

Primera versión completa, solo español (es-419).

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
- Instalador por usuario sin administrador (Inno Setup) con `esgram --quit`, casilla de inicio automático y `scripts\release.ps1` reproducible (hash fijado del diccionario).

### Notas
- El instalador no está firmado (SmartScreen avisará).
- Inglés y otros idiomas: fases posteriores. Conector de IA opcional por lotes: fase posterior.
