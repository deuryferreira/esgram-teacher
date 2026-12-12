import * as state from "../state.js";
import * as api from "../api.js";
import { el, row, toggle, report, status } from "../ui.js";

function number(key, min, max) {
  const input = el("input", { type: "number", min, max, step: 1 });
  input.value = state.get("learning", key);
  input.addEventListener("change", async () => {
    const r = await state.set("learning", key, Number(input.value));
    report(r, input, () => (input.value = state.get("learning", key)));
  });
  return input;
}

export function render(root) {
  root.append(
    el("h1", {}, "Aprendizaje y privacidad"),
    el("p", { class: "lead" }, "ESGRAM aprende de tus correcciones. Guarda solo palabras sueltas (nunca frases) y todo se queda en tu equipo."),
    el(
      "fieldset",
      {},
      el("legend", {}, "Privacidad"),
      row("Aprender de mis correcciones", "Si lo apagas deja de registrar; lo ya aprendido se conserva.", toggle(state, "privacy", "learn")),
      row("Usar lo aprendido", "Excepciones, palabras propias y orden al ciclar.", toggle(state, "learning", "apply")),
    ),
    el(
      "details",
      {},
      el("summary", {}, "Umbrales y contexto"),
      el(
        "fieldset",
        {},
        row("Deshacer una corrección tantas veces la desactiva", "2 a 10.", number("exceptions_after", 2, 10)),
        row("Palabra desconocida vista tantas veces se respeta", "2 a 20.", number("known_after", 2, 20)),
        row("…en al menos tantos días distintos", "1 a 30.", number("known_min_days", 1, 30)),
        row("Al ciclar, primero lo que sueles elegir", null, toggle(state, "learning", "personal_order")),
        row("Ordenar según la palabra anterior", "«todo esta» ofrece «está» primero.", toggle(state, "learning", "context_order")),
        row("Autocorregir por contexto", "Solo con confianza muy alta.", toggle(state, "learning", "context_auto")),
        row("Elecciones necesarias para autocorregir por contexto", "3 a 20, en 2 o más días.", number("context_after", 3, 20)),
      ),
    ),
  );

  const box = el("fieldset", {}, el("legend", {}, "Lo aprendido"));
  root.append(box);

  async function paint() {
    const data = await api.getLearned();
    box.replaceChildren(el("legend", {}, "Lo aprendido"));
    const forget = (word) =>
      el(
        "button",
        {
          type: "button",
          "aria-label": `Olvidar ${word}`,
          onclick: async () => {
            await api.forgetWord(word);
            status("Olvidado. Se aplica en menos de un minuto.");
            paint();
          },
        },
        "Olvidar",
      );
    if (!data.exceptions.length && !data.known.length) {
      box.append(el("div", { class: "row" }, el("span", { class: "muted" }, data.exists ? "Todavía no hay excepciones ni palabras propias." : "Aún no hay nada aprendido.")));
    }
    for (const [typed, fixed] of data.exceptions) {
      box.append(el("div", { class: "row" }, el("span", { class: "what" }, `${typed} → ${fixed}`, el("small", {}, "Ya no se corrige")), forget(typed)));
    }
    for (const w of data.known) {
      box.append(el("div", { class: "row" }, el("span", { class: "what" }, w, el("small", {}, "Palabra propia: se respeta")), forget(w)));
    }
    if (data.exists) {
      box.append(
        el(
          "div",
          { class: "row" },
          el("span", { class: "muted" }, "Los cambios se aplican en menos de un minuto."),
          el(
            "button",
            {
              type: "button",
              onclick: async () => {
                if (confirm("Se borrará todo lo aprendido. No se puede deshacer. ¿Continuar?")) {
                  await api.clearLearned();
                  paint();
                }
              },
            },
            "Borrar todo",
          ),
        ),
      );
    }
  }
  paint().catch((e) => status(String(e), true));
}
