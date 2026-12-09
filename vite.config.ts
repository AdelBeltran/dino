import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// El backend Rust (axum) escucha en 127.0.0.1:8787 dentro de la app Tauri.
// En desarrollo Vite reenvía /api y /ws a ese servidor.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
    proxy: {
      "/api": { target: "http://127.0.0.1:8787", changeOrigin: true },
      "/ws": { target: "ws://127.0.0.1:8787", ws: true },
    },
  },
  build: {
    target: "es2022",
    outDir: "dist",
    rollupOptions: { input: { main: "index.html" } },
  },
});
