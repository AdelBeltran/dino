export type TimerState = {
  tipo: "temporizador" | "cronometro";
  titulo: string;
  nota: string;
  pausado: boolean;
  transcurrido: number;
  duracion?: number;
  restante?: number;
};

export type MeetingState = {
  activa: boolean;
  fase: "escuchando" | "resumiendo";
  titulo: string;
  nota: string;
  transcurrido: number;
  nivel: number;
  puntos: number;
  ultimo: string;
  lista?: { hora: string; texto: string }[];
  tramos?: number;
  error: string;
  microfono: boolean;
};

export function noteText(html: string) {
  if (!html) return "";
  if (!/<[a-z][\s\S]*>/i.test(html)) return html;
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("br").forEach((node) => node.replaceWith("\n"));
  doc.querySelectorAll("p, li, h2, h3, h4, div, summary").forEach((node) => node.append("\n"));
  return (doc.body.textContent || "").replace(/\n{3,}/g, "\n\n").trim();
}

export type Nota = {
  id: string;
  titulo: string;
  contenido: string;
  carpeta: string;
  fecha: string;
  creada: string;
  actualizada: string;
  extracto?: string;
};

export type Snapshot<T> = { value: T; at: number };

export function snap<T>(value: T): Snapshot<T> {
  return { value, at: performance.now() };
}

/** Segundos vivos desde la última lectura: restante para temporizador, transcurrido para cronómetro. */
export function liveTimer(shot: Snapshot<TimerState | null>) {
  const item = shot.value;
  if (!item) return null;
  const drift = item.pausado ? 0 : (performance.now() - shot.at) / 1000;
  const elapsed = item.transcurrido + drift;
  if (item.tipo === "temporizador") {
    const total = item.duracion || 1;
    const left = Math.max(0, (item.restante ?? total) - drift);
    return { seconds: left, progress: Math.min(1, Math.max(0, left / total)), elapsed };
  }
  return { seconds: elapsed, progress: (elapsed % 60) / 60, elapsed };
}

export function clock(seconds: number, countdown = false) {
  const whole = countdown ? Math.ceil(seconds - 0.05) : Math.floor(seconds);
  const safe = Math.max(0, whole);
  const hours = Math.floor(safe / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  const secs = safe % 60;
  const pad = (value: number) => String(value).padStart(2, "0");
  return hours ? `${hours}:${pad(minutes)}:${pad(secs)}` : `${pad(minutes)}:${pad(secs)}`;
}

export async function fetchTimer(): Promise<TimerState | null> {
  const response = await fetch("/api/temporizador", { cache: "no-store" });
  if (!response.ok) throw new Error("temporizador");
  const data = (await response.json()) as { actual?: TimerState | null };
  return data.actual || null;
}

export async function timerAction(body: Record<string, unknown>) {
  const response = await fetch("/api/temporizador", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = (await response.json()) as { actual?: TimerState | null; detail?: string };
  if (!response.ok) throw new Error(typeof data.detail === "string" ? data.detail : "");
  return data.actual || null;
}

export async function meetingAction(body: Record<string, unknown>) {
  const response = await fetch("/api/reunion", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = (await response.json()) as { reunion?: MeetingState | null; detail?: string };
  if (!response.ok) throw new Error(typeof data.detail === "string" ? data.detail : "");
  return data.reunion || null;
}
