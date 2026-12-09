import "./bridge";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { Island } from "./Island";
import "./styles.css";

const island = new URLSearchParams(window.location.search).has("isla");
if (island) document.documentElement.classList.add("isla-root");

createRoot(document.getElementById("root")!).render(
  <StrictMode>{island ? <Island /> : <App />}</StrictMode>,
);
