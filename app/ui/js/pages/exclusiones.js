import * as state from "../state.js";
import * as api from "../api.js";
import { el, row, status, toggle } from "../ui.js";

const list = (key) => [...(state.get("exclusions", key) ?? [])];

async function write(key, value) {
  const r = await state.set("exclusions", key, value);
  if (r.ok) status("Guardado ✓");
  else status(r.message, true);
  return r.ok;
}

const LANGS = [
  ["en-US", "English (US)"],
  ["es-419", "Español"],
];
const langList = (code) => [...(state.get("languages", code) ?? [])];

async function writeLang(code, value) {
  const r = await state.set("languages", code, value);
  if (r.ok) status("Guardado ✓");
  else status(r.message, true);
  return r.ok;
}

/** «Idioma por aplicación»: cada programa de la lista usa su idioma en vez del general. */
function languageBox(onChange) {
  const box = el("fieldset", {}, el("legend", {}, "Idioma por aplicación"));
  box.append(
    row(
      "Detectar el idioma de cada oración",
      "Si están instalados los dos idiomas, pasa a inglés o español según las palabras que escribes (necesita al menos dos palabras claras). Evita, por ejemplo, abrir «¿» en «how are you?». Se queda con el idioma detectado hasta que cambies de programa o de campo. También puedes cambiarlo a mano desde el icono de la bandeja.",
      toggle(state, "languages", "detect"),
    ),
  );
  const rows = LANGS.flatMap(([code, label]) => langList(code).map((exe) => ({ code, label, exe })));
  if (!rows.length) {
    box.append(el("div", { class: "row" }, el("span", { class: "muted" }, "Todas usan el idioma general.")));
  }
  for (const { code, label, exe } of rows) {
    box.append(
      el(
        "div",
        { class: "row" },
        el("code", {}, exe),
        el("span", { class: "muted" }, label),
        el(
          "button",
          {
            type: "button",
            "aria-label": `Quitar ${exe} de ${label}`,
            onclick: async () => {
              if (await writeLang(code, langList(code).filter((x) => x !== exe))) onChange();
            },
          },
          "Quitar",
        ),
      ),
    );
  }
  const input = el("input", { type: "text", placeholder: "slack.exe", "aria-label": "Nombre del programa" });
  const sel = el("select", { "aria-label": "Idioma" });
  const installed = new Map((state.state.data.languages ?? []).map((l) => [l.code, l.available]));
  for (const [code, label] of LANGS) {
    const missing = installed.size && installed.get(code) === false;
    sel.append(el("option", { value: code, disabled: missing }, missing ? `${label} (no instalado)` : label));
  }
  const add = async () => {
    const exe = await api.normalizeExe(input.value);
    if (!exe) return status("Escribe el nombre del programa (por ejemplo slack.exe).", true);
    if (LANGS.some(([code]) => langList(code).includes(exe))) {
      return status("Ese programa ya tiene idioma: quítalo antes de cambiarlo.", true);
    }
    if (await writeLang(sel.value, [...langList(sel.value), exe])) onChange();
  };
  input.addEventListener("keydown", (e) => e.key === "Enter" && add());
  box.append(
    el("div", { class: "row" }, input, sel, el("button", { type: "button", onclick: add }, "Añadir")),
    el("p", { class: "muted" }, "Se aplica al cambiar de ventana. Un navegador es un solo programa: no distingue sitios web."),
  );
  return box;
}

export function render(root) {
  const d = () => state.state.data;
  const removed = () => new Set(list("remove").map((x) => x.toLowerCase()));
  const container = el("div", {});
  root.append(
    el("h1", {}, "Aplicaciones"),
    el("p", { class: "lead" }, "En las aplicaciones excluidas ESGRAM no corrige nada (las contraseñas se ignoran siempre). Aquí también eliges un idioma distinto para ciertos programas."),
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
    container.append(languageBox(paint), mineBox, base);
  }
  paint();
}
