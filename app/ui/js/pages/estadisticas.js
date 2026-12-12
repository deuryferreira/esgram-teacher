import * as api from "../api.js";
import { el, status } from "../ui.js";

function table(headers, rows) {
  const t = el("table", {}, el("thead", {}, el("tr", {}, ...headers.map((h) => el("th", { scope: "col" }, h)))));
  const body = el("tbody", {});
  for (const r of rows) body.append(el("tr", {}, ...r.map((c) => el("td", {}, String(c)))));
  t.append(body);
  return t;
}

export function render(root) {
  root.append(el("h1", {}, "Estadísticas"), el("p", { class: "lead" }, "Resumen de lo que ESGRAM ha visto. Solo palabras sueltas, guardadas en tu equipo."));
  const box = el("div", {});
  root.append(box);
  api
    .getStats()
    .then((s) => {
      if (!s.exists) return box.append(el("p", { class: "muted" }, "Aún no hay datos."));
      box.append(
        el(
          "fieldset",
          {},
          el("legend", {}, "Totales"),
          el("dl", { class: "about" }, ...[["Correcciones distintas", s.corrections], ["Aceptadas", s.accepted], ["Deshechas", s.undone], ["Palabras desconocidas", s.unknown]].flatMap(([k, v]) => [el("dt", {}, k), el("dd", {}, String(v))])),
        ),
      );
      if (s.top_undone.length) box.append(el("fieldset", {}, el("legend", {}, "Más deshechas"), table(["Escrita", "Corregida", "Veces"], s.top_undone)));
      if (s.top_unknown.length) box.append(el("fieldset", {}, el("legend", {}, "Desconocidas más vistas"), table(["Palabra", "Veces"], s.top_unknown)));
    })
    .catch((e) => status(String(e), true));
}
