// Pequeños constructores de DOM (sin innerHTML: todo texto va con textContent).
export function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") node.className = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else if (v !== false && v != null) node.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children) node.append(c);
  return node;
}

let statusTimer;
export function status(text, isError = false) {
  const s = document.getElementById("status");
  s.textContent = text;
  s.classList.toggle("err", isError);
  clearTimeout(statusTimer);
  if (!isError) statusTimer = setTimeout(() => (s.textContent = ""), 2500);
}

let idCounter = 0;
/** Una fila «etiqueta + control» con la etiqueta enlazada al control. */
export function row(label, hint, control) {
  const id = `c${++idCounter}`;
  control.id = id;
  const what = el("label", { class: "what", for: id }, label);
  if (hint) what.append(el("small", {}, hint));
  return el("div", { class: "row" }, what, control);
}

/** Casilla que guarda al cambiar. */
export function toggle(state, table, key) {
  const box = el("input", { type: "checkbox" });
  box.checked = Boolean(state.get(table, key));
  box.addEventListener("change", async () => {
    const r = await state.set(table, key, box.checked);
    report(r, box, () => (box.checked = Boolean(state.get(table, key))));
  });
  return box;
}

/** Muestra «Guardado» o el error y revierte el control si falló. */
export function report(result, _control, revert) {
  if (result.ok) status("Guardado ✓");
  else {
    status(result.message, true);
    revert();
  }
}
