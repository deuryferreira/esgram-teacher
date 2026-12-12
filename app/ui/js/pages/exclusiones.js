import * as state from "../state.js";
import * as api from "../api.js";
import { el, status } from "../ui.js";

const list = (key) => [...(state.get("exclusions", key) ?? [])];

async function write(key, value) {
  const r = await state.set("exclusions", key, value);
  if (r.ok) status("Guardado ✓");
  else status(r.message, true);
  return r.ok;
}

export function render(root) {
  const d = () => state.state.data;
  const removed = () => new Set(list("remove").map((x) => x.toLowerCase()));
  const container = el("div", {});
  root.append(
    el("h1", {}, "Aplicaciones"),
    el("p", { class: "lead" }, "En estas aplicaciones ESGRAM no corrige nada. Las contraseñas ya se ignoran siempre."),
    container,
  );

  function paint() {
    container.replaceChildren();

    // Del usuario
    const mine = list("apps");
    const mineBox = el("fieldset", {}, el("legend", {}, "Tus exclusiones"));
    if (!mine.length) mineBox.append(el("div", { class: "row" }, el("span", { class: "muted" }, "Ninguna todavía.")));
    for (const exe of mine) {
      mineBox.append(
        el(
          "div",
          { class: "row" },
          el("code", {}, exe),
          el(
            "button",
            {
              type: "button",
              "aria-label": `Quitar ${exe}`,
              onclick: async () => {
                if (await write("apps", mine.filter((x) => x !== exe))) paint();
              },
            },
            "Quitar",
          ),
        ),
      );
    }

    const input = el("input", { type: "text", placeholder: "código.exe", "aria-label": "Nombre del programa" });
    const add = async (raw) => {
      const exe = await api.normalizeExe(raw);
      if (!exe) return status("Escribe el nombre del programa (por ejemplo code.exe).", true);
      if (mine.includes(exe)) return status("Ya está en la lista.", true);
      if (await write("apps", [...mine, exe])) paint();
    };
    input.addEventListener("keydown", (e) => e.key === "Enter" && add(input.value));
    mineBox.append(
      el("div", { class: "row" }, input, el("button", { type: "button", onclick: () => add(input.value) }, "Añadir")),
    );

    // Selector de abiertas
    const picker = el("div", {});
    const pickBtn = el(
      "button",
      {
        type: "button",
        onclick: async () => {
          picker.replaceChildren(el("p", { class: "muted" }, "Buscando…"));
          const apps = await api.listOpenApps();
          const skip = new Set([...mine, ...d().default_exclusions.filter((x) => !removed().has(x))]);
          const rows = apps.filter((a) => !skip.has(a.exe));
          picker.replaceChildren(
            ...(rows.length
              ? rows.map((a) =>
                  el(
                    "div",
                    { class: "row" },
                    el("span", { class: "what" }, a.exe, el("small", {}, a.title)),
                    el("button", { type: "button", onclick: () => add(a.exe) }, "Excluir"),
                  ),
                )
              : [el("p", { class: "muted" }, "No hay otras aplicaciones con ventana abierta.")]),
          );
        },
      },
      "Elegir de las aplicaciones abiertas",
    );
    mineBox.append(el("div", { class: "row" }, pickBtn), picker);

    // De fábrica
    const base = el("fieldset", {}, el("legend", {}, "De fábrica"));
    const off = removed();
    for (const exe of d().default_exclusions) {
      const cb = el("input", { type: "checkbox", "aria-label": `Excluir ${exe}` });
      cb.checked = !off.has(exe);
      cb.addEventListener("change", async () => {
        const next = cb.checked ? list("remove").filter((x) => x.toLowerCase() !== exe) : [...list("remove"), exe];
        if (!(await write("remove", next))) cb.checked = !cb.checked;
      });
      base.append(el("div", { class: "row" }, el("code", {}, exe), cb));
    }
    container.append(mineBox, base);
  }
  paint();
}
