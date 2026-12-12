# Lista de comprobación manual de la v1.0

Marca cada punto en una instalación real antes de etiquetar `v1.0.0`. Lo ya probado por automatización queda anotado.

## Instalador
- [x] Instalar en carpeta temporal sin administrador (silencioso).
- [x] Actualizar encima con el corrector abierto (lo cierra solo).
- [x] Desinstalar: borra archivos y entrada de Windows, conserva `%APPDATA%\esgram`.
- [x] Casilla de inicio automático deja `[startup] enabled = true` en una config nueva.
- [ ] Asistente con ventanas: textos en español, accesos del menú Inicio, «Iniciar ESGRAM ahora».
- [ ] Cuenta limpia: primer inicio crea `config.toml` y `nombres.txt`.
- [ ] Reinstalar tras desinstalar: se mantiene lo aprendido.
- [ ] Iniciar con Windows: activar, cerrar sesión, comprobar que arranca; desactivar y comprobar que no.
- [ ] `scripts\release.ps1` completo (`SHA256SUMS.txt` correcto).

## Corrección en aplicaciones reales
- [ ] Bloc de notas (incluido el `¿` retroactivo que fallaba a veces).
- [ ] Chrome (campo de texto de una web y cuadro de búsqueda).
- [ ] Word.
- [ ] Un chat (Slack/Teams) y un editor de código (debe respetar las exclusiones que elijas).
- [ ] Una terminal: no corrige nada.
- [ ] Un campo de contraseña: no corrige nada.

## Atajos y bandeja
- [ ] Corregir/ciclar, deshacer y activar/desactivar en Chrome y Word.
- [ ] Menú «Reiniciar»: vuelve solo y sin avisar de instancia duplicada.
- [ ] Efecto visual con la pantalla al 150 % de DPI (posición y nitidez).

## Configuración
- [ ] «Configuración…» abre la ventana; una segunda vez la trae al frente.
- [ ] Cambiar `auto_close` y ver que el corrector lo aplica en un par de segundos.
- [ ] Romper `config.toml` a mano: la ventana avisa y «Restaurar de fábrica» deja una copia `.bak`.
- [ ] Editar `config.toml` en el Bloc de notas con la ventana abierta y guardar un cambio: avisa del conflicto.
- [ ] Excluir el Bloc de notas con el selector de apps abiertas.
- [ ] `nombres.txt` desde la ventana: guardar, ver que corrige el nombre; error con la línea si el formato falla.
- [ ] Olvidar una palabra aprendida y ver que desaparece en `esgram-cli aprendido`.
- [ ] Errores de tecleo en `auto` (`hoal`, `tarbajo`) y en `suggest`.
- [ ] Con el corrector cerrado, la ventana muestra «ESGRAM no está en ejecución».
