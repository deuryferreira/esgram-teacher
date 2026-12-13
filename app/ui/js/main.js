import * as state from "./state.js";
import * as api from "./api.js";
import { el, status } from "./ui.js";
import * as general from "./pages/general.js";
import * as acerca from "./pages/acerca.js";
import * as atajos from "./pages/atajos.js";
import * as exclusiones from "./pages/exclusiones.js";
import * as aprendizaje from "./pages/aprendizaje.js";
import * as diccionario from "./pages/diccionario.js";
import * as estadisticas from "./pages/estadisticas.js";

const pages = { general, atajos, exclusiones, aprendizaje, diccionario, estadisticas, acerca };
const root = document.getElementById("page");
const banner = document.getElementById("banner");

function renderBanner(error) {
  banner.hidden = !error;
  banner.replaceChildren();
  if (!error) return;
  banner.append(
    el("strong", {}, "config.toml no es válido. "),
    document.createTextNode(`${error} ESGRAM sigue usando la configuración anterior.`),
    el(
      "div",
      { class: "actions" },
      el("button", { onclick: () => api.openConfigEditor() }, "Abrir en el editor"),
      el("button", { onclick: () => state.load().catch((e) => status(String(e), true)) }, "Reintentar"),
      el(
        "button",
        {
          onclick: async () => {
            if (confirm("Se guardará una copia como config.toml.bak y se volverá a los valores de fábrica. ¿Continuar?")) {
              await state.reset();
            }
          },
        },
        "Restaurar de fábrica",
      ),
    ),
  );
}

function show() {
  const name = (location.hash || "#general").slice(1);
  const page = pages[name] ?? general;
  document.querySelectorAll(".side a").forEach((a) => {
    if (a.dataset.page === name) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  });
  // La versión siempre a la vista: barra lateral y título de la ventana.
  const v = state.state.data.version;
  if (v) {
    const brand = document.querySelector(".brand");
    if (brand) brand.textContent = `ESGRAM v${v}`;
    document.title = `ESGRAM ${v} · Configuración`;
  }
  root.replaceChildren();
  root.classList.toggle("readonly", Boolean(state.state.data.error));
  page.render(root);
}

let lastError;
state.onChange((data, kind) => {
  // Se vuelve a pintar al recargar o cuando cambia el estado de error; un guardado normal no.
  if (kind === "reload" || data.error !== lastError) {
    lastError = data.error;
    renderBanner(data.error);
    show();
  }
});

window.addEventListener("hashchange", show);
state
  .load()
  .then(show)
  .catch((e) => status(String(e), true));

// Aviso si el corrector residente no está en marcha (se revisa cada 5 s).
const offline = document.getElementById("offline");
const checkRunning = () => api.engineRunning().then((on) => (offline.hidden = on)).catch(() => {});
checkRunning();
setInterval(checkRunning, 5000);
