import * as api from "../api.js";
import { el, status } from "../ui.js";

export function render(root) {
  const area = el("textarea", { id: "names", rows: 18, spellcheck: "false", "aria-describedby": "names-help" });
  const msg = el("p", { class: "muted", "aria-live": "polite" }, "");
  let stamp = [0, 0];
  let saved = "";

  const save = el("button", { type: "button", class: "primary" }, "Guardar");
  save.addEventListener("click", async () => {
    try {
      const f = await api.saveNames(area.value, stamp);
      stamp = f.stamp;
      saved = f.text;
      msg.textContent = "";
      status("Guardado ✓");
    } catch (e) {
      const text = String(e);
      msg.textContent = text;
      status(text, true);
      if (text.startsWith("conflicto")) msg.textContent += " Recarga la página con «Recargar».";
    }
  });
  const reload = el("button", { type: "button" }, "Recargar");
  reload.addEventListener("click", () => load());

  async function load() {
    const f = await api.readNames();
    area.value = f.text;
    saved = f.text;
    stamp = f.stamp;
    msg.textContent = "";
  }

  root.append(
    el("h1", {}, "Diccionario personal"),
    el("p", { class: "lead", id: "names-help" }, "Nombres propios y apellidos: una línea por nombre. Con «→» defines cómo corregirlo («Jose → José»); sin flecha, se respeta tal cual. Las líneas que empiezan por # son comentarios."),
    el("label", { for: "names", class: "muted" }, "Contenido de nombres.txt"),
    area,
    el("div", { class: "row" }, msg, el("span", {}, reload, " ", save)),
  );
  load().catch((e) => status(String(e), true));
}
