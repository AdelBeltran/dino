let last = "";

/** Deja el fallo en errores.log, junto al programa. */
export function reportError(origen: string, mensaje: string) {
  const text = mensaje.trim().slice(0, 8000);
  if (!text || text === last) return;
  last = text;
  void fetch("/api/errores", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ origen, mensaje: text }),
  }).catch(() => {});
}
