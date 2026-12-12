# Marca ESGRAM

Logo: una **e** serif blanca en 3D sobre turquesa, con el **acento** naranja: la tilde que ESGRAM escribe por ti.
Imagen de referencia aportada por el autor del proyecto (`source/logo-3d.webp` / `.png`, 1254 × 1254); todo lo demás se deriva de ella.

| Archivo | Uso |
|---|---|
| `source/logo-3d.png` | Imagen maestra (raster) |
| `esgram-app-icon-1024.png` | Icono de la app: la imagen con esquinas redondeadas |
| `icons/` | PNG 32–512 e `icon.ico` (16–256) |
| `concepts/` | Primera ronda de conceptos en SVG (histórico) |

- `crates/desktop/build.rs` incrusta `icons/icon.ico` en `esgram.exe`; `app/icons/` (Tauri) se regeneró desde la misma imagen (`icon.icns` de macOS sin tocar).
- El icono de la bandeja (`crates/desktop/src/icon.rs`) usa el mismo icono de la app (fondo verde opaco, e blanca), reducido a 64 × 64 en `tray_icon.bin`. Los estados se marcan con un punto: ámbar (app excluida), rojo (error); en pausa va en grises.
- No hay versión vectorial todavía: si se necesita para imprenta o web, hay que vectorizar la imagen.
