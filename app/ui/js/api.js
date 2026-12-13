// Envoltorios de los comandos de Rust. La UI nunca pasa rutas: solo valores de configuración.
const { invoke } = window.__TAURI__.core;

export const getState = () => invoke("get_state");
export const save = (patch, stampSeen) => invoke("save", { patch, stampSeen });
export const resetDefaults = () => invoke("reset_defaults");
export const openConfigEditor = () => invoke("open_config_editor");
export const openConfigFolder = () => invoke("open_config_folder");
export const listOpenApps = () => invoke("list_open_apps");
export const normalizeExe = (text) => invoke("normalize_exe", { text });
export const getLearned = () => invoke("get_learned");
export const forgetWord = (word) => invoke("forget_word", { word });
export const clearLearned = () => invoke("clear_learned");
export const readNames = () => invoke("read_names");
export const saveNames = (text, stampSeen) => invoke("save_names", { text, stampSeen });
export const importPack = (text, stampSeen) => invoke("import_pack", { text, stampSeen });
export const exportPack = (name, description) => invoke("export_pack", { name, description });
export const getStats = () => invoke("get_stats");
export const engineRunning = () => invoke("engine_running");
