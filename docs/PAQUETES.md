# Paquetes de diccionario (`.esgpack`)

Un paquete es un archivo de texto UTF-8 con palabras de un tema (medicina, derecho, tecnología…)
que se **suma** a tu diccionario personal (`nombres.txt`). Nunca pisa lo que ya tienes.

```text
# esgram-pack 1
# nombre: Medicina
# idioma: es-419
# descripción: Términos clínicos frecuentes
# --
Bradicardia
hipertension -> hipertensión
Oscar
```

- La primera línea con contenido debe ser `# esgram-pack 1`; `nombre` es obligatorio; `idioma` por
  ahora solo admite `es-419` (el diccionario personal es del español).
- Tras `# --` va el cuerpo, **igual que `nombres.txt`**: `Palabra` (esa forma, y si va sin tilde se
  respeta tal cual) o `escrita -> Forma` (corrige a esa forma). Una palabra por entrada, solo
  letras. Hasta 20 000 entradas.
- El cuerpo se valida entero antes de escribir nada: si una línea está mal, no se importa nada.
- Como todo son comentarios y `nombres.txt`, un paquete también es un `nombres.txt` válido.

## Usarlos

Ventana de configuración → **Diccionario** → *Paquetes de diccionario*:
**Importar paquete…** suma el archivo (te dice cuántas palabras añadió y cuántas ya tenías) y
**Exportar mis palabras…** guarda tu lista actual como paquete para compartirla. Hay una muestra
en `data/packs/ejemplo-medico.esgpack`.

## Límites (hoy)

- Solo español. Sin firmas ni catálogo en línea: los paquetes se comparten como archivos.
- Una sola capa: al importar, las entradas pasan a ser tuyas (no se pueden «desinstalar» en
  bloque; el bloque queda marcado con `# --- Paquete: nombre ---` para borrarlo a mano).
- El conector de IA (S20) podrá producir paquetes con este mismo formato.
