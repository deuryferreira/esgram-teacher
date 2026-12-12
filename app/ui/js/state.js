import * as api from "./api.js";

// Copia local del estado + cola de guardados (un parche a la vez, para no chocar con el stamp).
export const state = { data: null };
let queue = Promise.resolve();
const listeners = new Set();

export const onChange = (fn) => listeners.add(fn);
const notify = (kind = "save") => listeners.forEach((fn) => fn(state.data, kind));

export async function load() {
  state.data = await api.getState();
  notify("reload");
}

/** Lee un valor efectivo: get("engine", "auto_close"); `table = null` para claves de primer nivel (`language`). */
export const get = (table, key) => (table == null ? state.data.values[key] : state.data.values[table]?.[key]);

/** Guarda un cambio. Devuelve una promesa con `{ok}` o `{ok:false, message}`. */
export function set(table, key, value) {
  const run = async () => {
    try {
      state.data = await api.save([{ path: table == null ? [key] : [table, key], value }], state.data.stamp);
      notify();
      return { ok: true };
    } catch (e) {
      const message = String(e);
      if (message.startsWith("conflicto")) await load();
      return { ok: false, message };
    }
  };
  queue = queue.then(run, run);
  return queue;
}

export async function reset() {
  state.data = await api.resetDefaults();
  notify("reload");
}
