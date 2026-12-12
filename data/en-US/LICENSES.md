# Licencias de los datos de en-US

El **código** de ESGRAM es `MIT OR Apache-2.0`. Los **datos** descargados y el índice derivado
(`en-US.esgdict`) tienen licencias propias y **nunca se incluyen en el binario**: se distribuyen
como archivo aparte junto al ejecutable. Las excepciones `overrides.tsv` y `golden.tsv` son datos
propios de ESGRAM.

## SCOWL / Hunspell en_US (léxico)

- Proyecto: <http://wordlist.sourceforge.net> — «en_US Hunspell Dictionary», versión 2020.12.07,
  empaquetado por `wooorm/dictionaries` (commit fijado en `SOURCES.toml`).
- Licencia: la de SCOWL (Kevin Atkinson y otros), permisiva: permite usar, copiar, modificar y
  distribuir con aviso de copyright; el texto completo se conserva en
  `data/build/en-US/LICENSE-scowl.txt` tras `esgram-dict fetch --lang en-US`.

## FrequencyWords (frecuencias)

- Proyecto: <https://github.com/hermitdave/FrequencyWords> — lista `content/2018/en/en_50k.txt`,
  derivada de subtítulos de OpenSubtitles.
- Licencia: **CC-BY-SA-4.0** (atribución y compartir igual).
- Uso: solo se toma el **orden de frecuencia**; no decide qué palabras son válidas.

## Índice derivado (`en-US.esgdict`)

Obra combinada de SCOWL y FrequencyWords (CC-BY-SA-4.0). Al redistribuirlo hay que mantener estas
atribuciones y licenciarlo de forma compatible con ambas.
