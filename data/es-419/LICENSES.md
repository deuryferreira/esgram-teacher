# Licencias de los datos de es-419

El **código** de ESGRAM es `MIT OR Apache-2.0`. Los **datos** descargados y el índice
derivado (`es-419.esgdict`) tienen licencias propias y **nunca se incluyen en el binario**:
se distribuyen como archivo aparte junto al ejecutable.

## RLA-ES (léxico)

- Proyecto: <https://github.com/sbosio/rla-es> — versión 2.9 (2025-01-01), variante `es`.
- Licencia: triple, a elegir libremente: GPL-3.0+, LGPL-3.0+ o **MPL-1.1+**.
- **Elección de ESGRAM: MPL.** Su copyleft es por archivo y convive con código MIT/Apache.
  No usar la opción GPL: obligaría a licenciar el conjunto bajo GPL.
- El texto completo viene en el `.oxt` (`MPL-1.1.txt`, `LICENSE.md`) y se conserva en
  `data/build/rla-es/` tras `esgram-dict fetch`.

## FrequencyWords (frecuencias)

- Proyecto: <https://github.com/hermitdave/FrequencyWords> — lista `content/2018/es/es_50k.txt`,
  derivada de subtítulos de OpenSubtitles.
- Licencia: **CC-BY-SA-4.0** (atribución y compartir igual).
- Uso: solo se toma el **orden de frecuencia** de las formas; no decide qué palabras son válidas.

## Índice derivado (`es-419.esgdict`)

Obra combinada de RLA-ES (MPL) y FrequencyWords (CC-BY-SA-4.0). Al redistribuirlo hay que
mantener esta atribución y licenciarlo de forma compatible con ambas.

## Nombres y apellidos (`nombres.tsv`)

- Fuente: **Wikidata**, datos de dominio público (**CC0 1.0**). Etiquetas en español de apellidos
  y nombres de pila de origen español, obtenidas con `esgram-dict names-fetch` (snapshot en
  `data/es-419/names/wikidata.tsv`) más un complemento manual (`names/extra.tsv`).
- `esgram-dict names` lo convierte, de forma determinista, en `data/es-419/nombres.tsv`.
- Al ser CC0 **sí se embebe en el binario** (no mezcla con el léxico MPL: la regla de seguridad
  contra el léxico se evalúa en ejecución).

