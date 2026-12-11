const { invoke } = window.__TAURI__.core;

invoke("engine_version").then((v) => {
  document.getElementById("version").textContent = `motor: v${v}`;
});
