import { useEffect, useState } from "react";
import { fill, type Lang } from "./i18n";

/** Un servidor de IA encontrado en este PC (lo devuelve /api/servidor/detectar). */
export type FoundServer = {
  id: string;
  nombre: string;
  url: string;
  tipo: string;
  activo: boolean;
  puedeArrancar: boolean;
  modelos: string[];
};

const COPY = {
  es: {
    title: "Encontrados en este PC",
    looking: "Buscando Ollama, LM Studio y otros servidores…",
    none: "No encontré servidores de IA en este PC. Si usas uno, ábrelo y busca de nuevo.",
    again: "Buscar de nuevo",
    use: "Usar",
    inUse: "En uso",
    start: "Encender",
    starting: "Encendiendo…",
    off: "Instalado, apagado",
    models: "{n} modelos",
    oneModel: "1 modelo",
    noModels: "Sin modelos cargados",
  },
  en: {
    title: "Found on this PC",
    looking: "Looking for Ollama, LM Studio and other servers…",
    none: "No AI servers found on this PC. If you use one, open it and search again.",
    again: "Search again",
    use: "Use",
    inUse: "In use",
    start: "Turn on",
    starting: "Turning on…",
    off: "Installed, turned off",
    models: "{n} models",
    oneModel: "1 model",
    noModels: "No models loaded",
  },
  hi: {
    title: "इस PC पर मिले",
    looking: "Ollama, LM Studio और दूसरे सर्वर खोजे जा रहे हैं…",
    none: "इस PC पर कोई AI सर्वर नहीं मिला। अगर आप कोई इस्तेमाल करते हैं, तो उसे खोलकर फिर खोजें।",
    again: "फिर खोजें",
    use: "इस्तेमाल करें",
    inUse: "इस्तेमाल में",
    start: "चालू करें",
    starting: "चालू हो रहा है…",
    off: "इंस्टॉल है, बंद है",
    models: "{n} मॉडल",
    oneModel: "1 मॉडल",
    noModels: "कोई मॉडल नहीं",
  },
} as const;

function asServer(item: Record<string, unknown>): FoundServer {
  return {
    id: String(item.id || ""),
    nombre: String(item.nombre || item.id || ""),
    url: String(item.url || ""),
    tipo: String(item.tipo || "openai"),
    activo: Boolean(item.activo),
    puedeArrancar: Boolean(item.puedeArrancar),
    modelos: Array.isArray(item.modelos) ? item.modelos.filter((m): m is string => typeof m === "string" && Boolean(m)) : [],
  };
}

/**
 * Busca solo los servidores de IA del PC al abrirse y los ofrece con un clic:
 * "Usar" rellena dirección, tipo y modelos; "Encender" arranca Ollama / LM Studio si están apagados.
 */
export function ServerFinder({
  lang,
  variant,
  currentUrl,
  onUse,
}: {
  lang: Lang;
  variant: "settings" | "setup";
  currentUrl: string;
  onUse: (server: FoundServer) => void;
}) {
  const t = COPY[lang] ?? COPY.es;
  const [servers, setServers] = useState<FoundServer[] | null>(null);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [round, setRound] = useState(0);
  const same = (a: string, b: string) => a.trim().replace(/\/+$/, "").toLowerCase() === b.trim().replace(/\/+$/, "").toLowerCase();

  useEffect(() => {
    let cancel = false;
    setServers(null);
    setError("");
    void fetch("/api/servidor/detectar")
      .then((response) => response.json())
      .then((data: { servidores?: Record<string, unknown>[] }) => {
        if (cancel) return;
        const list = Array.isArray(data.servidores) ? data.servidores.map(asServer).filter((s) => s.id) : [];
        setServers(list);
        // Primera vez sin servidor configurado: se elige solo el primero que ya está encendido.
        // El que ya está configurado: trae su lista de modelos sin pulsar nada.
        const mine = currentUrl.trim() ? list.find((s) => s.activo && same(s.url, currentUrl)) : undefined;
        const ready = mine || (!currentUrl.trim() ? list.find((s) => s.activo && s.modelos.length) : undefined);
        if (ready) onUse(ready);
      })
      .catch(() => {
        if (!cancel) setServers([]);
      });
    return () => {
      cancel = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [round]);

  async function turnOn(server: FoundServer) {
    setBusy(server.id);
    setError("");
    try {
      const response = await fetch("/api/servidor/arrancar", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id: server.id }),
      });
      const data = (await response.json().catch(() => ({}))) as Record<string, unknown>;
      if (!response.ok) throw new Error(String(data.detail || ""));
      const ready = asServer(data);
      setServers((list) => (list || []).map((s) => (s.id === ready.id ? ready : s)));
      onUse(ready);
    } catch (exc) {
      setError(exc instanceof Error && exc.message ? exc.message : t.none);
    } finally {
      setBusy("");
    }
  }

  const note = variant === "setup" ? "setup-note tight" : "settings-note";
  const btn = (kind: "primary" | "ghost") => (variant === "setup" ? `setup-mini${kind === "primary" ? " primary" : ""}` : `upd-btn ${kind}`);

  return (
    <div className={`server-finder ${variant}`}>
      <div className="server-finder-head">
        <strong>{t.title}</strong>
        <button type="button" className={btn("ghost")} disabled={servers === null || Boolean(busy)} onClick={() => setRound((n) => n + 1)}>
          {t.again}
        </button>
      </div>
      {servers === null ? <p className={note}>{t.looking}</p> : null}
      {servers && !servers.length ? <p className={note}>{t.none}</p> : null}
      {servers?.map((server) => {
        const inUse = server.activo && same(server.url, currentUrl);
        const count = server.modelos.length;
        const detail = !server.activo
          ? t.off
          : count === 0
            ? t.noModels
            : count === 1
              ? t.oneModel
              : fill(t.models, { n: String(count) });
        return (
          <div key={server.id} className={`server-found${inUse ? " on" : ""}`}>
            <span className={`server-dot${server.activo ? " live" : ""}`} aria-hidden="true" />
            <div className="server-found-text">
              <strong>{server.nombre}</strong>
              <span>
                {detail} · {server.url.replace("http://", "")}
              </span>
            </div>
            {inUse ? (
              <span className={variant === "setup" ? "setup-ready-pill" : "model-reco"}>{t.inUse}</span>
            ) : server.activo ? (
              <button type="button" className={btn("primary")} disabled={Boolean(busy)} onClick={() => onUse(server)}>
                {t.use}
              </button>
            ) : server.puedeArrancar ? (
              <button type="button" className={btn("primary")} disabled={Boolean(busy)} onClick={() => void turnOn(server)}>
                {busy === server.id ? t.starting : t.start}
              </button>
            ) : null}
          </div>
        );
      })}
      {error ? <p className={`${note} error`}>{error}</p> : null}
    </div>
  );
}
