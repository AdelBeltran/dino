import { STR, fill, type Lang } from "./i18n";

export type Repeat = "una" | "diario" | "semana" | "mes" | "cron";
export type ActionKind = "ninguna" | "programa" | "cmd" | "ia";

export type Tarea = {
  id: string;
  titulo: string;
  nota: string;
  fecha: string;
  hora: string;
  repetir: Repeat;
  dias: number[];
  diasMes: number[];
  cron: string;
  accion: { tipo: ActionKind; valor: string };
  activa: boolean;
  hecha: boolean;
  proxima?: string;
  ultimaVez?: string;
  ultimoResultado?: string;
};

export type TareaDraft = Omit<Tarea, "id" | "proxima" | "ultimaVez" | "ultimoResultado"> & { id?: string };

const LOCALE: Record<Lang, string> = { es: "es-CO", en: "en-US", hi: "hi-IN" };

export function todayIso() {
  const now = new Date();
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

export function emptyTask(): TareaDraft {
  const soon = new Date(Date.now() + 60 * 60 * 1000);
  const pad = (value: number) => String(value).padStart(2, "0");
  return {
    titulo: "",
    nota: "",
    fecha: todayIso(),
    hora: `${pad(soon.getHours())}:00`,
    repetir: "una",
    dias: [],
    diasMes: [],
    cron: "",
    accion: { tipo: "ninguna", valor: "" },
    activa: true,
    hecha: false,
  };
}

export function asTask(value: unknown): Tarea | null {
  if (!value || typeof value !== "object") return null;
  const data = value as Record<string, unknown>;
  if (typeof data.id !== "string") return null;
  const action = (data.accion || {}) as Record<string, unknown>;
  const repeat = ["una", "diario", "semana", "mes", "cron"].includes(String(data.repetir)) ? (data.repetir as Repeat) : "una";
  const kind = ["ninguna", "programa", "cmd", "ia"].includes(String(action.tipo)) ? (action.tipo as ActionKind) : "ninguna";
  return {
    id: data.id,
    titulo: String(data.titulo || ""),
    nota: String(data.nota || ""),
    fecha: String(data.fecha || ""),
    hora: String(data.hora || "09:00"),
    repetir: repeat,
    dias: Array.isArray(data.dias) ? data.dias.map(Number).filter(Boolean) : [],
    diasMes: Array.isArray(data.diasMes) ? data.diasMes.map(Number).filter(Boolean) : [],
    cron: String(data.cron || ""),
    accion: { tipo: kind, valor: String(action.valor || "") },
    activa: data.activa !== false,
    hecha: data.hecha === true,
    proxima: typeof data.proxima === "string" ? data.proxima : "",
    ultimaVez: typeof data.ultimaVez === "string" ? data.ultimaVez : "",
    ultimoResultado: typeof data.ultimoResultado === "string" ? data.ultimoResultado : "",
  };
}

export async function fetchTasks(): Promise<Tarea[]> {
  const response = await fetch("/api/tareas", { cache: "no-store" });
  if (!response.ok) throw new Error("tareas");
  const data = (await response.json()) as { tareas?: unknown[] };
  return (data.tareas || []).map(asTask).filter((item): item is Tarea => item !== null);
}

export function formatDate(iso: string, lang: Lang) {
  const [year, month, day] = iso.split("-").map(Number);
  if (!year || !month || !day) return iso;
  return new Date(year, month - 1, day).toLocaleDateString(LOCALE[lang], { weekday: "short", day: "numeric", month: "short" });
}

export function formatNext(iso: string | undefined, lang: Lang) {
  if (!iso) return "";
  const moment = new Date(iso);
  if (Number.isNaN(moment.getTime())) return iso;
  const today = new Date();
  const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1);
  const time = moment.toLocaleTimeString(LOCALE[lang], { hour: "2-digit", minute: "2-digit" });
  const copy = STR[lang];
  if (moment.toDateString() === today.toDateString()) return fill(copy.tasksToday, { time });
  if (moment.toDateString() === tomorrow.toDateString()) return fill(copy.tasksTomorrow, { time });
  return `${moment.toLocaleDateString(LOCALE[lang], { weekday: "short", day: "numeric", month: "short" })} · ${time}`;
}

export function nextParts(iso: string | undefined, lang: Lang) {
  if (!iso) return null;
  const moment = new Date(iso);
  if (Number.isNaN(moment.getTime())) return null;
  const today = new Date();
  const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1);
  const isToday = moment.toDateString() === today.toDateString();
  const copy = STR[lang];
  const day = isToday
    ? copy.islaGroupToday
    : moment.toDateString() === tomorrow.toDateString()
      ? fill(copy.tasksTomorrow, { time: "" }).replace(/[\s·,]+$/, "")
      : moment.toLocaleDateString(LOCALE[lang], { weekday: "short", day: "numeric" });
  return { time: moment.toLocaleTimeString(LOCALE[lang], { hour: "2-digit", minute: "2-digit" }), day, isToday };
}

export function describeTask(task: Pick<Tarea, "repetir" | "fecha" | "hora" | "dias" | "diasMes" | "cron">, lang: Lang) {
  const copy = STR[lang];
  const names = copy.tasksWeekNames.split(",");
  if (task.repetir === "diario") return fill(copy.tasksWhenDaily, { time: task.hora });
  if (task.repetir === "semana") {
    const days = [...task.dias].sort().map((day) => names[day - 1] || "").filter(Boolean).join(", ");
    return fill(copy.tasksWhenWeek, { days, time: task.hora });
  }
  if (task.repetir === "mes") return fill(copy.tasksWhenMonth, { days: [...task.diasMes].sort((a, b) => a - b).join(", "), time: task.hora });
  if (task.repetir === "cron") return fill(copy.tasksWhenCron, { expr: task.cron });
  return fill(copy.tasksWhenOnce, { date: formatDate(task.fecha, lang), time: task.hora });
}
