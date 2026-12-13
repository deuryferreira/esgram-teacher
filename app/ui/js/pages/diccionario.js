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

  // Paquetes de diccionario (S19): archivos .esgpack que se suman sin pisar lo tuyo.
  const pick = el("input", { type: "file", accept: ".esgpack,.txt", hidden: "" });
  const importBtn = el("button", { type: "button" }, "Importar paquete…");
  importBtn.addEventListener("click", () => pick.click());
  pick.addEventListener("change", async () => {
    const file = pick.files && pick.files[0];
    pick.value = "";
    if (!file) return;
    try {
      const r = await api.importPack(await file.text(), stamp);
      area.value = r.file.text;
      saved = r.file.text;
      stamp = r.file.stamp;
      msg.textContent = "";
      status(r.added + " palabras añadidas de «" + r.name + "»" + (r.skipped ? " (" + r.skipped + " ya las tenías)" : "") + " ✓");
    } catch (e) {
      msg.textContent = String(e);
      status(String(e), true);
    }
  });
  const packName = el("input", { type: "text", id: "pack-name", placeholder: "Nombre del paquete", maxlength: "60" });
  const exportBtn = el("button", { type: "button" }, "Exportar mis palabras…");
  exportBtn.addEventListener("click", async () => {
    try {
      if (area.value !== saved) throw new Error("Guarda primero los cambios para exportarlos.");
      const text = await api.exportPack(packName.value || "Mis palabras", "");
      const url = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
      const a = el("a", { href: url, download: (packName.value || "mis-palabras").replace(/[^\p{L}\p{N}_-]+/gu, "-") + ".esgpack" });
      document.body.append(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 5000);
      status("Paquete exportado ✓");
    } catch (e) {
      msg.textContent = String(e.message || e);
      status(String(e.message || e), true);
    }
  });

  root.append(
    el("h1", {}, "Diccionario personal"),
    el("p", { class: "lead", id: "names-help" }, "Nombres propios y apellidos: una línea por nombre. Con «→» defines cómo corregirlo («Jose → José»); sin flecha, se respeta tal cual. Las líneas que empiezan por # son comentarios."),
    el("label", { for: "names", class: "muted" }, "Contenido de nombres.txt"),
    area,
    el("div", { class: "row" }, msg, el("span", {}, reload, " ", save)),
    el("h2", {}, "Paquetes de diccionario"),
    el("p", { class: "muted" }, "Un paquete es un archivo de texto (.esgpack) con palabras de un tema —medicina, derecho, tecnología…—. Al importarlo se suma a tu lista sin pisar nada de lo tuyo. Más en docs/PAQUETES.md."),
    el("div", { class: "row" }, packName, el("span", {}, importBtn, " ", exportBtn)),
    pick,
  );
  load().catch((e) => status(String(e), true));
}
