import * as state from "../state.js";
import { el, row, toggle, report } from "../ui.js";

function select(table, key, options) {
  const sel = el("select", {});
  for (const [value, label] of options) sel.append(el("option", { value }, label));
  sel.value = state.get(table, key);
  sel.addEventListener("change", async () => {
    const r = await state.set(table, key, sel.value);
    report(r, sel, () => (sel.value = state.get(table, key)));
  });
  return sel;
}

function number(table, key, min, max) {
  const input = el("input", { type: "number", min, max, step: 1 });
  input.value = state.get(table, key);
  input.addEventListener("change", async () => {
    const r = await state.set(table, key, Number(input.value));
    report(r, input, () => (input.value = state.get(table, key)));
  });
  return input;
}

export function render(root) {
  root.append(
    el("h1", {}, "General"),
    el("p", { class: "lead" }, "Los cambios se aplican solos en un par de segundos."),
  );

  root.append(
    el(
      "fieldset",
      {},
      el("legend", {}, "Corrección"),
      row("Autocorrección al iniciar", "Corrige las tildes al cerrar cada palabra. También se activa desde el icono de la bandeja.", toggle(state, "engine", "autocorrect")),
      row("Abrir ¿ y ¡ al escribir ? o !", "Si escribes «?» o «!» sin apertura, añade «¿» o «¡» al inicio de la oración.", toggle(state, "engine", "retro_open")),
      row("Cerrar ¿ y ¡ automáticamente", "Al escribir «¿» o «¡» inserta también el cierre.", toggle(state, "engine", "auto_close")),
      row(
        "Errores de tecleo",
        "«Con el atajo» ofrece candidatos al pulsarlo; «Automático» los corrige solos (reglas muy estrictas).",
        select("typos", "mode", [
          ["off", "Desactivado"],
          ["suggest", "Con el atajo"],
          ["auto", "Automático"],
        ]),
      ),
    ),
    el(
      "fieldset",
      {},
      el("legend", {}, "Aplicación"),
      row("Iniciar con Windows", null, toggle(state, "startup", "enabled")),
      row("Efecto visual junto al cursor", "Una animación breve al reemplazar o deshacer.", toggle(state, "effects", "enabled")),
      row(
        "Estilo del efecto",
        null,
        select("effects", "style", [
          ["glass", "Cristal"],
          ["minimal", "Mínimo"],
        ]),
      ),
    ),
    el(
      "details",
      {},
      el("summary", {}, "Avanzado"),
      el(
        "fieldset",
        {},
        row("Pausa al escribir la corrección (ms)", "Súbela si una aplicación pierde letras (0 a 20).", number("engine", "inject_pace_ms", 0, 20)),
      ),
    ),
  );
}
