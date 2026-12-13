import * as state from "../state.js";
import * as api from "../api.js";
import { el } from "../ui.js";

export function render(root) {
  const d = state.state.data;
  const item = (k, v) => [el("dt", {}, k), el("dd", {}, v)];
  root.append(
    el("h1", {}, "Acerca de"),
    el("p", { class: "lead" }, "ESGRAM corrige las tildes mientras escribes, en cualquier aplicación. Todo ocurre en tu equipo."),
    el(
      "dl",
      { class: "about" },
      ...item("Versión de ESGRAM", `v${d.version}`),
      ...item("Configuración", d.config_path),
      ...item("Nombres propios", d.names_path),
      ...item("Lo aprendido", d.learn_path),
    ),
    el("p", {}, el("button", { onclick: () => api.openConfigFolder() }, "Abrir la carpeta de ESGRAM")),
  );
}
