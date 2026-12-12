import * as state from "../state.js";
import { el, status } from "../ui.js";

const ACTIONS = [
  ["correct", "Corregir / ciclar la palabra anterior", "Pulsa de nuevo para pasar a la siguiente forma."],
  ["undo", "Deshacer la última corrección", null],
  ["toggle", "Activar o desactivar la autocorrección", null],
];

const MODS = [
  ["Ctrl", "Ctrl"],
  ["Shift", "Mayús"],
  ["Alt", "Alt"],
  ["Win", "Win"],
];

const KEYS = [
  ["Space", "Espacio"],
  ["Backspace", "Retroceso"],
  ["Tab", "Tab"],
  ["Insert", "Insert"],
  ["Delete", "Supr"],
  ["Home", "Inicio"],
  ["End", "Fin"],
  ["PageUp", "Re Pág"],
  ["PageDown", "Av Pág"],
  ...Array.from({ length: 12 }, (_, i) => [`F${i + 1}`, `F${i + 1}`]),
  ...[..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"].map((c) => [c, c]),
];

/** `"Ctrl+Shift+Space"` → `{mods:Set, key}`; vacío o desconocido → sin atajo. */
function split(text) {
  const mods = new Set();
  let key = "";
  for (const part of String(text || "").split("+")) {
    const p = part.trim();
    if (MODS.some(([m]) => m.toLowerCase() === p.toLowerCase())) {
      mods.add(MODS.find(([m]) => m.toLowerCase() === p.toLowerCase())[0]);
    } else if (p) key = KEYS.find(([k]) => k.toLowerCase() === p.toLowerCase())?.[0] ?? "";
  }
  return { mods, key };
}

const join = ({ mods, key }) => (key ? [...MODS.map(([m]) => m).filter((m) => mods.has(m)), key].join("+") : "");

/** Convierte un `keydown` en el nombre de tecla que entiende config.toml. */
function keyName(e) {
  if (/^F\d{1,2}$/.test(e.key)) return e.key;
  if (e.code.startsWith("Key")) return e.code.slice(3);
  if (e.code.startsWith("Digit")) return e.code.slice(5);
  const map = { Space: "Space", Backspace: "Backspace", Tab: "Tab", Insert: "Insert", Delete: "Delete", Home: "Home", End: "End", PageUp: "PageUp", PageDown: "PageDown" };
  return map[e.code] ?? "";
}

function editor(action, title, hint) {
  const cur = split(state.get("hotkeys", action));
  const sel = el("select", { "aria-label": "Tecla" }, el("option", { value: "" }, "(desactivado)"));
  for (const [v, label] of KEYS) sel.append(el("option", { value: v }, label));
  sel.value = cur.key;

  const boxes = MODS.map(([m, label]) => {
    const cb = el("input", { type: "checkbox" });
    cb.checked = cur.mods.has(m);
    return { m, cb, label: el("label", {}, cb, ` ${label}`) };
  });

  const preview = el("code", {}, "");
  const current = () => ({ mods: new Set(boxes.filter((b) => b.cb.checked).map((b) => b.m)), key: sel.value });
  const refresh = () => (preview.textContent = join(current()) || "desactivado");
  refresh();

  async function commit() {
    refresh();
    const r = await state.set("hotkeys", action, join(current()));
    if (r.ok) status("Guardado ✓");
    else {
      status(r.message, true);
      const back = split(state.get("hotkeys", action));
      boxes.forEach((b) => (b.cb.checked = back.mods.has(b.m)));
      sel.value = back.key;
      refresh();
    }
  }
  boxes.forEach((b) => b.cb.addEventListener("change", commit));
  sel.addEventListener("change", commit);

  const rec = el("button", { type: "button" }, "Grabar");
  rec.addEventListener("click", () => {
    rec.textContent = "Pulsa el atajo… (Esc cancela)";
    const onKey = (e) => {
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return;
      e.preventDefault();
      window.removeEventListener("keydown", onKey, true);
      rec.textContent = "Grabar";
      const name = keyName(e);
      if (e.key === "Escape" || !name) return;
      boxes.forEach((b) => (b.cb.checked = { Ctrl: e.ctrlKey, Shift: e.shiftKey, Alt: e.altKey, Win: e.metaKey }[b.m]));
      sel.value = name;
      commit();
    };
    window.addEventListener("keydown", onKey, true);
  });

  const what = el("div", { class: "what" }, title);
  if (hint) what.append(el("small", {}, hint));
  return el(
    "fieldset",
    {},
    el("legend", {}, title),
    el("div", { class: "row" }, el("div", { class: "what" }, "Atajo actual: ", preview, hint ? el("small", {}, hint) : ""), rec),
    el("div", { class: "row mods" }, ...boxes.map((b) => b.label), sel),
  );
}

export function render(root) {
  root.append(
    el("h1", {}, "Atajos"),
    el("p", { class: "lead" }, "Combina modificadores y una tecla. Ctrl+Alt no se permite (es AltGr) y los atajos no pueden repetirse."),
    ...ACTIONS.map(([a, t, h]) => editor(a, t, h)),
  );
}
