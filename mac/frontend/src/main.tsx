import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { Island } from "./Island";
import { reportError } from "./reportError";
import "./styles.css";

window.addEventListener("error", (event) => {
  const error = event.error;
  const text = error instanceof Error ? error.stack || error.message : event.message;
  reportError("interfaz", text || "error");
});
window.addEventListener("unhandledrejection", (event) => {
  const reason = event.reason;
  const text = reason instanceof Error ? reason.stack || reason.message : String(reason ?? "");
  reportError("interfaz", text);
});

const island = new URLSearchParams(window.location.search).has("isla");
if (island) document.documentElement.classList.add("isla-root");
// En macOS la ventana de la isla es transparente: la píldora y los paneles pintan su propio fondo.
if (island && /Mac/i.test(navigator.platform || navigator.userAgent)) document.documentElement.classList.add("isla-mac");

createRoot(document.getElementById("root")!).render(
  <StrictMode>{island ? <Island /> : <App />}</StrictMode>,
);
