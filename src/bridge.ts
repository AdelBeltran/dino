// Puente de escritorio: la interfaz espera `window.pywebview.api.*` (como con pywebview).
// Dentro de Tauri cada método llama al comando Rust del mismo nombre (src-tauri/src/desktop/commands.rs).
// En un navegador normal no se define nada y la interfaz funciona como página web.
import { invoke } from "@tauri-apps/api/core";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

const done = (cmd: string, args?: Record<string, unknown>): Promise<void> =>
  invoke(cmd, args).then(() => undefined);

if (window.__TAURI_INTERNALS__ && !window.pywebview) {
  window.pywebview = {
    api: {
      // Ventana principal
      estado: (info) => done("estado", { data: info ?? {} }),
      nivel: (who, bars) => done("nivel", { who: String(who ?? ""), bars: Array.isArray(bars) ? bars : [] }),
      calmar: (colgar) => done("calmar", { colgar: Boolean(colgar) }),
      elegir_archivos: () => invoke<string[]>("elegir_archivos"),
      // Isla
      abrir: () => done("abrir"),
      ultimo: () => invoke<unknown>("ultimo"),
      forma: (x, y, w, h, scale) => done("forma", { x, y, w, h, scale }),
      agarrar: () => done("agarrar"),
      arrastrar: () => done("arrastrar"),
      soltar: () => done("soltar"),
      cancelar: () => done("cancelar"),
      silenciar: (apagado) => done("silenciar", { apagado: Boolean(apagado) }),
      llamar: () => done("llamar"),
      panel: (alto) => done("panel", { alto: Number(alto) || 0 }),
      archivo: (rutas) => invoke<boolean>("archivo", { rutas: Array.isArray(rutas) ? rutas : [] }),
      alterado: () => done("alterado"),
    },
  };

  // Los componentes escuchan "pywebviewready" al montarse: se avisa cuando la página cargó
  // y otra vez un poco después por si React montó más tarde (los oyentes son idempotentes).
  const ready = () => window.dispatchEvent(new Event("pywebviewready"));
  if (document.readyState === "complete") window.setTimeout(ready, 0);
  else window.addEventListener("load", () => window.setTimeout(ready, 0), { once: true });
  window.setTimeout(ready, 800);
}

export {};
