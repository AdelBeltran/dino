import { AnimatePresence, motion } from "framer-motion";
import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ACTIVITIES, Dust, Mascot, type Mood, type Play, type Pose, type SpeechMouth } from "./Mascot";
import { STR, applyOs, asLang, callModelLabel, chatLabel, fill, shellName, toneLabel, type Lang } from "./i18n";
import { LocalCatalog, asPiece, emptyPiece, sizeBucket, sizeOptions, type CatalogAction, type LocalPiece, type SizeBucket } from "./LocalCatalog";
import { readSse } from "./sse";
import { MASCOTS, asMascot, nameOf, type MascotId } from "./mascots";
import { playChime } from "./voice";
import { setNovaLevel } from "./orbe/novaLevel";
import { Setup } from "./Setup";
import { PcMismatch } from "./PcMismatch";
import { ServerFinder } from "./ServerFinder";
import { termsText } from "./terms";
import { About } from "./About";
import { TasksSettings } from "./TasksSettings";
import { TimerSettings } from "./TimerSettings";
import { NotesSettings } from "./NotesSettings";

const NOTIF_DISMISSED_KEY = "dino-notif-dismissed";

function loadDismissedNotifs(): Record<string, boolean> {
  try {
    const raw = JSON.parse(localStorage.getItem(NOTIF_DISMISSED_KEY) || "{}");
    return raw && typeof raw === "object" ? (raw as Record<string, boolean>) : {};
  } catch {
    return {};
  }
}

type SettingsTab = "general" | "assistant" | "intelligence" | "notifications" | "tasks" | "timer" | "notes" | "policies";

type OsInfo = {
  id?: "windows" | "mac" | string;
  nombre?: string;
  version?: string;
  compilacion?: string;
  bits?: string;
  arquitectura?: string;
};

type ToolState = {
  id: string;
  command: string;
  explanation: string;
  cwd: string;
  running: boolean;
  stdout?: string;
  stderr?: string;
  exitCode?: number;
};

type Item =
  | { kind: "user"; id: string; text: string }
  | { kind: "assistant"; id: string; text: string; mascota?: string }
  | { kind: "narration"; id: string; text: string; mascota?: string }
  | { kind: "error"; id: string; text: string }
  | { kind: "status"; id: string; text: string }
  | { kind: "tool"; id: string; tool: ToolState };

const VOICE_STATUS_ID = "local-voice-status";

type ChatSummary = { id: string; titulo: string; actualizado: string };

type CallWho = "" | "yo" | "ia";

const VOICE_BANDS = [2, 4, 6, 9, 13, 18, 25, 34, 46, 62];

function voiceBands(analyser: AnalyserNode | null, buffer: Uint8Array<ArrayBuffer>) {
  const bars = new Array<number>(VOICE_BANDS.length - 1).fill(0);
  if (!analyser) return bars;
  analyser.getByteFrequencyData(buffer);
  for (let band = 0; band < bars.length; band += 1) {
    let sum = 0;
    const from = VOICE_BANDS[band];
    const to = VOICE_BANDS[band + 1];
    for (let bin = from; bin < to; bin += 1) sum += buffer[bin] ?? 0;
    bars[band] = Math.min(1, Math.pow(sum / (to - from) / 255, 1.4) * 1.9);
  }
  return bars;
}

type VoiceNow = { who: CallWho; bars: number[] };

const BAND_COUNT = VOICE_BANDS.length - 1;

function clock(ms: number) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(total / 60);
  return `${String(minutes).padStart(2, "0")}:${String(total % 60).padStart(2, "0")}`;
}

function CallPanel({
  voiceRef,
  who,
  working,
  labels,
  micMuted,
  onMute,
  onHangUp,
}: {
  voiceRef: { current: VoiceNow };
  who: CallWho;
  working: string;
  labels: { title: string; yo: string; ia: string; idle: string; hangUp: string; micMute: string; micUnmute: string };
  micMuted: boolean;
  onMute: () => void;
  onHangUp: () => void;
}) {
  const barsRef = useRef<HTMLSpanElement>(null);
  const [startedAt] = useState(() => Date.now());
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    let frame = 0;
    const tick = () => {
      frame = requestAnimationFrame(tick);
      const el = barsRef.current;
      if (!el) return;
      const { bars } = voiceRef.current;
      Array.from(el.children).forEach((child, index) => {
        const band = index < BAND_COUNT ? BAND_COUNT - 1 - index : index - BAND_COUNT;
        (child as HTMLElement).style.transform = `scaleY(${0.1 + (bars[band] ?? 0) * 0.9})`;
      });
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [voiceRef]);

  const line = working || (who === "yo" ? labels.yo : who === "ia" ? labels.ia : labels.idle);

  return (
    <motion.div
      className="call-panel"
      data-who={working ? "work" : who || "idle"}
      initial={{ opacity: 0, y: 10, scale: 0.97 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, y: 6, scale: 0.97 }}
      transition={{ duration: 0.22, ease: "easeOut" }}
    >
      <div className="call-head">
        <span className="call-badge">
          <span className="call-dot" />
          {labels.title}
        </span>
        <span className="call-clock">{clock(now - startedAt)}</span>
      </div>
      <span ref={barsRef} className="call-bars" aria-hidden="true">
        {Array.from({ length: BAND_COUNT * 2 }, (_, index) => (
          <i key={index} />
        ))}
      </span>
      <p className="call-who" aria-live="polite">
        {line}
      </p>
      <div className="call-actions">
        <div className="call-action">
          <button
            type="button"
            className={`call-mic${micMuted ? " off" : ""}`}
            aria-pressed={micMuted}
            aria-label={micMuted ? labels.micUnmute : labels.micMute}
            title={micMuted ? labels.micUnmute : labels.micMute}
            onClick={onMute}
          >
            {micMuted ? <MicOffIcon /> : <MicIcon />}
          </button>
          <span className="call-action-label">{micMuted ? labels.micUnmute : labels.micMute}</span>
        </div>
        <div className="call-action">
          <button type="button" className="call-hang" onClick={onHangUp} aria-label={labels.hangUp} title={labels.hangUp}>
            <HangUpIcon />
          </button>
          <span className="call-action-label">{labels.hangUp}</span>
        </div>
      </div>
    </motion.div>
  );
}

function itemsFrom(messages: { role?: string; content?: string; mascota?: string }[]): Item[] {
  const items: Item[] = [];
  for (const message of messages) {
    const text = (message.content || "").trim();
    if (!text) continue;
    if (message.role === "assistant") {
      items.push({ kind: "assistant", id: crypto.randomUUID(), text, mascota: message.mascota || "" });
    } else {
      items.push({ kind: "user", id: crypto.randomUUID(), text });
    }
  }
  return items;
}

function historyFrom(items: Item[]) {
  return items.flatMap((item) => {
    if (item.kind === "user") return [{ role: "user", content: item.text }];
    if (item.kind === "assistant" || item.kind === "narration") {
      return [{ role: "assistant", content: item.text, mascota: item.mascota || "" }];
    }
    return [];
  });
}

const IDLE_WAIT = 2 * 60 * 1000;

type Sensitivity = "baja" | "media" | "alta";
type ModelChoice = { id: string; nombre: string };
type SpeechVoice = { id: string; genero: "mujer" | "hombre" | "ambos"; tono: string };

const GEMINI_SPEECH: SpeechVoice[] = [
  { id: "Kore", genero: "mujer", tono: "Firme" },
  { id: "Sulafat", genero: "mujer", tono: "Cálida" },
  { id: "Orus", genero: "hombre", tono: "Firme" },
  { id: "Charon", genero: "hombre", tono: "Informativa" },
];
const OPENAI_SPEECH: SpeechVoice[] = [
  { id: "marin", genero: "mujer", tono: "Natural" },
  { id: "coral", genero: "mujer", tono: "Cálida" },
  { id: "cedar", genero: "hombre", tono: "Natural" },
  { id: "echo", genero: "hombre", tono: "Clara" },
  { id: "alloy", genero: "ambos", tono: "Neutra" },
];

function modelList(value: unknown, fallback: ModelChoice[]) {
  if (!Array.isArray(value)) return fallback;
  const next = value.filter((item): item is ModelChoice => {
    return Boolean(item) && typeof item.id === "string" && typeof item.nombre === "string";
  });
  return next.length ? next : fallback;
}

function speechList(value: unknown, fallback: SpeechVoice[]) {
  if (!Array.isArray(value)) return fallback;
  const next = value.filter((item): item is SpeechVoice => {
    return Boolean(item)
      && typeof item.id === "string"
      && (item.genero === "mujer" || item.genero === "hombre" || item.genero === "ambos")
      && typeof item.tono === "string";
  });
  return next.length ? next : fallback;
}

function voiceFallback(kind: "gemini" | "openai", genero: "mujer" | "hombre") {
  if (kind === "openai") return genero === "hombre" ? "cedar" : "marin";
  return genero === "hombre" ? "Orus" : "Kore";
}

function PrettySelect({
  id,
  label,
  value,
  options,
  onChange,
}: {
  id: string;
  label: string;
  value: string;
  options: ModelChoice[];
  onChange: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [place, setPlace] = useState({ top: 0, left: 0, width: 0, maxHeight: 220 });
  const current = options.find((item) => item.id === value)?.nombre || options[0]?.nombre || "";

  function placeMenu() {
    const node = buttonRef.current;
    if (!node) return;
    const rect = node.getBoundingClientRect();
    const below = window.innerHeight - rect.bottom - 12;
    const above = rect.top - 12;
    const openUp = below < 170 && above > below;
    const maxHeight = Math.max(120, Math.min(240, openUp ? above : below));
    setPlace({
      top: openUp ? Math.max(8, rect.top - 6 - maxHeight) : rect.bottom + 6,
      left: rect.left,
      width: rect.width,
      maxHeight,
    });
  }

  useEffect(() => {
    if (!open) return;
    placeMenu();
    const onDoc = (event: MouseEvent) => {
      const target = event.target as Node;
      if (rootRef.current?.contains(target)) return;
      if (document.getElementById(`${id}-menu`)?.contains(target)) return;
      setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("resize", placeMenu);
    window.addEventListener("scroll", placeMenu, true);
    document.addEventListener("mousedown", onDoc);
    document.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("resize", placeMenu);
      window.removeEventListener("scroll", placeMenu, true);
      document.removeEventListener("mousedown", onDoc);
      document.removeEventListener("keydown", onKey);
    };
  }, [open, id]);

  return (
    <div className="pretty-select" ref={rootRef}>
      <label htmlFor={id}>{label}</label>
      <button
        id={id}
        ref={buttonRef}
        type="button"
        className={open ? "open" : ""}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => {
          if (open) {
            setOpen(false);
            return;
          }
          placeMenu();
          setOpen(true);
        }}
      >
        <span>{current}</span>
        <ChevronIcon />
      </button>
      {open
        ? createPortal(
            <ul
              id={`${id}-menu`}
              className="pretty-menu"
              role="listbox"
              style={{ top: place.top, left: place.left, width: place.width, maxHeight: place.maxHeight }}
            >
              {options.map((item) => (
                <li key={`${id}-${item.id}`}>
                  <button
                    type="button"
                    role="option"
                    aria-selected={item.id === value}
                    className={item.id === value ? "on" : ""}
                    onClick={() => {
                      onChange(item.id);
                      setOpen(false);
                    }}
                  >
                    {item.nombre}
                  </button>
                </li>
              ))}
            </ul>,
            document.body,
          )
        : null}
    </div>
  );
}

type IntelProvider = "gemini" | "openai" | "anthropic" | "servidor" | "local" | "ninguna";
type IntelTab = Exclude<IntelProvider, "ninguna">;

type LocalModelRow = {
  id: string;
  nombre: string;
  bytes: number;
  recibidos: number;
  instalado: boolean;
  estado: string;
  porcentaje: number;
  detalle: string;
  orden: string;
  elegido: boolean;
  /** Ya estaba en el PC (Ollama, LM Studio…): no se descarga ni se borra desde Dino. */
  externo?: boolean;
  origen?: string;
};

type EarState = LocalPiece;

type EngineStep = { id: string; estado: string; porcentaje: number };

function engineStepLabel(
  id: string,
  t: {
    engineStepMotor: string;
    engineStepRuntime: string;
    engineStepModelo: string;
    engineStepChat: string;
    engineStepOido: string;
    engineStepLlamada: string;
    engineStepVoz: string;
  },
) {
  const labels: Record<string, string> = {
    motor: t.engineStepMotor,
    runtime: t.engineStepRuntime,
    modelo: t.engineStepModelo,
    chat: t.engineStepChat,
    oido: t.engineStepOido,
    llamada: t.engineStepLlamada,
    voz: t.engineStepVoz,
  };
  return labels[id] || id;
}

function asEar(data: Partial<EarState> | Record<string, unknown>): EarState {
  return asPiece(data as Record<string, unknown>);
}

type LocalNeeds = {
  texto: boolean;
  textoNombre: string;
  textoDescargando: boolean;
  voz: boolean;
  vozDescargando: boolean;
  oido: boolean;
  oidoDescargando: boolean;
};

type ReqCheck = {
  id: string;
  nombre: string;
  puede: boolean;
  ramOk: boolean;
  discoOk: boolean;
  ramMin: number;
  ramTotal: number;
  discoMin: number;
  discoLibre: number;
};

type BotAdvice = {
  recomendado: string;
  nombre: string;
  puede: boolean;
};

function asProvider(value: string | undefined): IntelProvider {
  if (value === "openai" || value === "anthropic" || value === "servidor" || value === "local" || value === "ninguna") return value;
  return "gemini";
}

function modelSize(bytes: number) {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  if (bytes > 0) return `${Math.max(1, Math.round(bytes / 1000))} KB`;
  return "0 MB";
}

function ModelBadge({ provider, name, brandName }: { provider: IntelProvider; name: string; brandName?: string }) {
  if (provider === "ninguna") return null;
  const brand = brandName || (provider === "openai" ? "ChatGPT" : provider === "anthropic" ? "Claude" : provider === "servidor" ? "Servidor" : provider === "local" ? "Local" : "Gemini");
  return (
    <div className={`model-badge ${provider}`} title={`${brand} · ${name}`}>
      <span className="model-mark" aria-hidden="true" />
      <span className="model-brand">{brand}</span>
      <span className="model-name">{name}</span>
    </div>
  );
}

function HistoryIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M5 7.5h14M5 12h14M5 16.5h9" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
    </svg>
  );
}

function ChevronIcon() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path d="M3.5 6.2 8 10.4l4.5-4.2" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function asSensitivity(value: unknown): Sensitivity {
  return value === "baja" || value === "alta" ? value : "media";
}

function asWakeThreshold(value: unknown): number {
  const number = Number(value);
  if (!Number.isFinite(number)) return 0.45;
  return Math.min(0.9, Math.max(0, Math.round(number * 20) / 20));
}

function providerError(data: Record<string, unknown>, lang: Lang) {
  const code = textOf(data, "code");
  const copy = STR[lang];
  if (code === "falta_clave") return copy.errNeedKey;
  if (code === "clave_rechazada") return copy.errBadKey;
  if (code === "sin_cupo") return copy.errQuota;
  if (code === "modelo") return copy.errModel;
  if (code === "red") return copy.errNetwork;
  return textOf(data, "text");
}

function textOf(data: Record<string, unknown>, key: string) {
  const value = data[key];
  return typeof value === "string" ? value : "";
}

export function App() {
  const [items, setItems] = useState<Item[]>([]);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [mood, setMood] = useState<Mood>("idle");
  const [detail, setDetail] = useState("");
  const [seconds, setSeconds] = useState(0);
  const [mascot, setMascot] = useState<MascotId>("dino");
  const name = nameOf(mascot);
  const [pickError, setPickError] = useState("");
  const [heard, setHeard] = useState("");
  const [onCall, setOnCall] = useState(false);
  const [sleepy, setSleepy] = useState(false);
  const [play, setPlay] = useState<Play>("rest");
  const [talking, setTalking] = useState(false);
  const talkingRef = useRef(false);
  talkingRef.current = talking;
  const [sensitivity, setSensitivity] = useState<Sensitivity>("media");
  const [wakeThreshold, setWakeThreshold] = useState(0.45);
  const sensitivityRef = useRef<Sensitivity>("media");
  sensitivityRef.current = sensitivity;
  const [lang, setLang] = useState<Lang>("es");
  const langRef = useRef<Lang>("es");
  langRef.current = lang;
  const [geminiKey, setGeminiKey] = useState("");
  const [openaiKey, setOpenaiKey] = useState("");
  const [provider, setProvider] = useState<IntelProvider>("gemini");
  const [intelTab, setIntelTab] = useState<IntelTab>("gemini");
  const [anthropicKey, setAnthropicKey] = useState("");
  const [showAnthropic, setShowAnthropic] = useState(false);
  const [anthropicModel, setAnthropicModel] = useState("claude-opus-5-5");
  const [anthropicModels, setAnthropicModels] = useState<ModelChoice[]>([
    { id: "claude-opus-5-5", nombre: "Claude Opus 5.5" },
    { id: "claude-sonnet-5-5", nombre: "Claude Sonnet 5.5" },
    { id: "claude-haiku-5-5", nombre: "Claude Haiku 5.5" },
    { id: "claude-fable-5-2", nombre: "Claude Fable 5.2" },
  ]);
  const [serverUrl, setServerUrl] = useState("");
  const [serverKey, setServerKey] = useState("");
  const [showServerKey, setShowServerKey] = useState(false);
  const [serverModel, setServerModel] = useState("");
  const [serverKind, setServerKind] = useState("openai");
  const [serverName, setServerName] = useState("");
  const [serverKinds, setServerKinds] = useState<ModelChoice[]>([
    { id: "openai", nombre: "Compatible con OpenAI" },
    { id: "ollama", nombre: "Ollama" },
    { id: "anthropic", nombre: "Compatible con Anthropic" },
  ]);
  const [serverModels, setServerModels] = useState<string[]>([]);
  const [serverBusy, setServerBusy] = useState(false);
  const [serverMsg, setServerMsg] = useState("");
  const [serverMsgError, setServerMsgError] = useState(false);
  const [sizeFilter, setSizeFilter] = useState<SizeBucket>("");
  const [intelBusy, setIntelBusy] = useState(false);
  const [intelMsg, setIntelMsg] = useState("");
  const [intelError, setIntelError] = useState(false);
  const [engine, setEngine] = useState<{ estado: string; porcentaje: number; detalle: string; nombre: string; pasos: EngineStep[] }>({
    estado: "inicio",
    porcentaje: 0,
    detalle: "",
    nombre: "",
    pasos: [],
  });
  const [engineErrorShown, setEngineErrorShown] = useState("");
  const [engineIntro, setEngineIntro] = useState<"off" | "on" | "done">("off");
  const [engineBusyHidden, setEngineBusyHidden] = useState(false);
  const engineIntroUsed = useRef(false);
  const [reqPassed, setReqPassed] = useState<Record<string, boolean>>({});
  const [reqModal, setReqModal] = useState<ReqCheck | null>(null);
  const [botModal, setBotModal] = useState<BotAdvice | null>(null);
  const [recommendedId, setRecommendedId] = useState("");
  const [localModels, setLocalModels] = useState<LocalModelRow[]>([
    { id: "qwen3.5:4b", nombre: "Qwen3.5 4B", bytes: 2_740_937_888, recibidos: 0, instalado: false, estado: "idle", porcentaje: 0, detalle: "", orden: "", elegido: false },
  ]);
  const [voice, setVoice] = useState<EarState>(emptyPiece(398_944_996));
  const [voiceMsg, setVoiceMsg] = useState("");
  const [ear, setEar] = useState<EarState>(emptyPiece(1_019_141_728));
  const [earMsg, setEarMsg] = useState("");
  const [localNeeds, setLocalNeeds] = useState<LocalNeeds | null>(null);
  const [showGemini, setShowGemini] = useState(false);
  const [showOpenai, setShowOpenai] = useState(false);
  const [keysReady, setKeysReady] = useState<boolean | null>(null);
  const [geminiModel, setGeminiModel] = useState("gemini-3.5-flash");
  const [openaiModel, setOpenaiModel] = useState("gpt-5.6-luna");
  const [voiceId, setVoiceId] = useState("es_MX-claude-high");
  const [gender, setGender] = useState<"mujer" | "hombre">("mujer");
  const [voiceGemini, setVoiceGemini] = useState("Kore");
  const [voiceOpenai, setVoiceOpenai] = useState("marin");
  const [hearing, setHearing] = useState("small");
  const [geminiModels, setGeminiModels] = useState<ModelChoice[]>([
    { id: "gemini-4-argon", nombre: "Gemini 4 Argon" },
    { id: "gemini-3.8-flash", nombre: "Gemini 3.8 Flash" },
    { id: "gemini-3.6-flash", nombre: "Gemini 3.6 Flash" },
    { id: "gemini-3.5-flash", nombre: "Gemini 3.5 Flash" },
    { id: "gemini-3.5-flash-lite", nombre: "Gemini 3.5 Flash-Lite" },
    { id: "gemini-3.1-pro-preview", nombre: "Gemini 3.1 Pro" },
  ]);
  const [openaiModels, setOpenaiModels] = useState<ModelChoice[]>([
    { id: "gpt-5.6-luna", nombre: "GPT-5.6 Luna" },
    { id: "gpt-6-luna", nombre: "GPT-6 Luna" },
    { id: "gpt-5.6-sol", nombre: "GPT-5.6 Sol" },
    { id: "gpt-6.1-terra", nombre: "GPT-6.1 Terra" },
    { id: "gpt-6.1-sol", nombre: "GPT-6.1 Sol" },
    { id: "gpt-6-astra", nombre: "GPT-6 Astra" },
  ]);
  const [geminiVoices, setGeminiVoices] = useState<SpeechVoice[]>(GEMINI_SPEECH);
  const [openaiVoices, setOpenaiVoices] = useState<SpeechVoice[]>(OPENAI_SPEECH);
  const [callModel, setCallModel] = useState("gemini-3.8-live-extended-thinking");
  const [callModels, setCallModels] = useState<ModelChoice[]>([
    { id: "gemini-3.8-live", nombre: "Gemini 3.8 Live · rápido" },
    { id: "gemini-3.8-live-extended-thinking", nombre: "Gemini 3.8 Live · piensa más" },
  ]);
  const callModelRef = useRef("gemini-3.8-live-extended-thinking");
  callModelRef.current = callModel;
  const [openaiCallModel, setOpenaiCallModel] = useState("gpt-realtime-2.1");
  const [openaiCallModels, setOpenaiCallModels] = useState<ModelChoice[]>([
    { id: "gpt-realtime-2.1", nombre: "GPT Realtime 2.1" },
  ]);
  const openaiCallModelRef = useRef("gpt-realtime-2.1");
  openaiCallModelRef.current = openaiCallModel;
  const geminiRef = useRef("");
  const openaiRef = useRef("");
  const providerRef = useRef<IntelProvider>("gemini");
  const geminiModelRef = useRef("gemini-3.5-flash");
  const openaiModelRef = useRef("gpt-5.6-luna");
  const voiceRef = useRef("es_MX-claude-high");
  const genderRef = useRef<"mujer" | "hombre">("mujer");
  const voiceGeminiRef = useRef("Kore");
  const voiceOpenaiRef = useRef("marin");
  const hearingRef = useRef("small");
  const keySave = useRef(Promise.resolve());
  const anthropicRef = useRef("");
  const anthropicModelRef = useRef("claude-opus-5-5");
  const serverUrlRef = useRef("");
  const serverKeyRef = useRef("");
  const serverModelRef = useRef("");
  const serverKindRef = useRef("openai");
  const serverNameRef = useRef("");
  anthropicRef.current = anthropicKey;
  anthropicModelRef.current = anthropicModel;
  serverUrlRef.current = serverUrl;
  serverKeyRef.current = serverKey;
  serverModelRef.current = serverModel;
  serverKindRef.current = serverKind;
  serverNameRef.current = serverName;
  geminiRef.current = geminiKey;
  openaiRef.current = openaiKey;
  providerRef.current = provider;
  geminiModelRef.current = geminiModel;
  openaiModelRef.current = openaiModel;
  voiceRef.current = voiceId;
  genderRef.current = gender;
  voiceGeminiRef.current = voiceGemini;
  voiceOpenaiRef.current = voiceOpenai;
  hearingRef.current = hearing;
  const mascotRef = useRef<MascotId>("dino");
  mascotRef.current = mascot;
  const startCallRef = useRef<() => void>(() => {});
  const callRef = useRef(false);
  const callLive = useRef(false);
  const callDuplex = useRef(false);
  const callMicPause = useRef(false);
  const alertHold = useRef(false);
  const alertStamp = useRef(0);
  const callSocket = useRef<WebSocket | null>(null);
  const speechInflight = useRef(0);
  const hushAt = useRef(0);
  const [poke, setPoke] = useState(0);
  const touching = useRef(false);
  const touchTimer = useRef(0);
  const lastTouch = useRef("");
  const [level, setLevel] = useState(0);
  const [mic, setMic] = useState<"starting" | "on" | "denied" | "unsupported">("starting");
  const micRef = useRef(mic);
  micRef.current = mic;
  const micWaiting = useRef(false);
  const [micMuted, setMicMuted] = useState(false);
  const micMutedRef = useRef(false);
  const wakeSocket = useRef<WebSocket | null>(null);
  const micGate = useRef<{ stop: () => void; start: () => void }>({ stop: () => {}, start: () => {} });
  const muteRef = useRef<(apagado?: boolean) => void>(() => {});
  const [micError, setMicError] = useState("");
  const [devices, setDevices] = useState<{ deviceId: string; label: string }[]>([]);
  const [deviceId, setDeviceId] = useState("");
  const [cameras, setCameras] = useState<{ deviceId: string; label: string }[]>([]);
  const [cameraId, setCameraId] = useState("");
  const cameraIdRef = useRef("");
  cameraIdRef.current = cameraId;
  const [camError, setCamError] = useState("");
  const [camTry, setCamTry] = useState(0);
  const camVideoRef = useRef<HTMLVideoElement | null>(null);
  const [prefsReady, setPrefsReady] = useState(false);
  const [needsSetup, setNeedsSetup] = useState<boolean | null>(null);
  const needsSetupRef = useRef<boolean | null>(null);
  needsSetupRef.current = needsSetup;
  const [pcMismatch, setPcMismatch] = useState(false);
  const pcMismatchRef = useRef(false);
  pcMismatchRef.current = pcMismatch;
  const [appVersion, setAppVersion] = useState("1.0.2");
  const [testing, setTesting] = useState(false);
  const [chatOpen, setChatOpen] = useState(true);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [files, setFiles] = useState<{ id: string; name: string; path: string }[]>([]);
  const [attachNote, setAttachNote] = useState("");
  const fileInput = useRef<HTMLInputElement>(null);
  const [chatId, setChatId] = useState<string>(() => crypto.randomUUID());
  const [chatTitle, setChatTitle] = useState("Nueva charla");
  const [chats, setChats] = useState<ChatSummary[]>([]);
  const chatIdRef = useRef<string>(chatId);
  chatIdRef.current = chatId;
  const chatReady = useRef(false);
  const openTicket = useRef("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsMenuOpen, setSettingsMenuOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [notificationsOpen, setNotificationsOpen] = useState(false);
  const [notifSeen, setNotifSeen] = useState<Record<string, boolean>>({});
  const [, setNotifDismissed] = useState<Record<string, boolean>>(loadDismissedNotifs);
  const [aboutOpen, setAboutOpen] = useState(false);
  const [userPcId, setUserPcId] = useState("");
  const [osInfo, setOsInfo] = useState<OsInfo | null>(null);
  const [idCopied, setIdCopied] = useState(false);
  const [islandOn, setIslandOn] = useState(true);
  const [islandContextAnimationsOn, setIslandContextAnimationsOn] = useState(true);
  const [tasksAlertOn, setTasksAlertOn] = useState(true);
  const [startupOn, setStartupOn] = useState(false);
  const [seen, setSeen] = useState(0);
  const thread = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const nameRef = useRef(name);
  const busyRef = useRef(busy);
  const sendRef = useRef<(text: string, speak?: boolean) => Promise<void>>(async () => {});
  const abortRef = useRef<AbortController | null>(null);
  const hangUpRef = useRef(() => {});
  const quietSince = useRef(0);
  const quietTimer = useRef(0);
  const callTools = useRef(0);
  const modelBusy = useRef(false);
  const audioCtxRef = useRef<AudioContext | null>(null);
  const micAnalyser = useRef<AnalyserNode | null>(null);
  const aiAnalyser = useRef<AnalyserNode | null>(null);
  const [callWho, setCallWho] = useState<CallWho>("");
  const callWhoRef = useRef<CallWho>("");
  const voiceNow = useRef<VoiceNow>({ who: "", bars: [] });
  const playAt = useRef(0);
  const playNodes = useRef<AudioBufferSourceNode[]>([]);
  const playRef = useRef({ data: new Float32Array(0), origin: 0, rate: 48000, armed: false });
  const userVoiceAt = useRef(0);
  const cutAudioUntil = useRef(0);
  const lastInterrupt = useRef(0);
  const userLiveId = useRef("");
  const modelLiveId = useRef("");
  const liveKind = useRef<"" | "user" | "assistant">("");
  const saidLive = useRef<{ user: string; assistant: string }>({ user: "", assistant: "" });

  useEffect(() => {
    if (!busy) return;
    setSeconds(0);
    const timer = window.setInterval(() => setSeconds((value) => value + 1), 1000);
    return () => window.clearInterval(timer);
  }, [busy]);

  useEffect(() => {
    const el = thread.current;
    if (!el) return;
    el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  }, [items, busy]);

  useEffect(() => {
    nameRef.current = name;
    document.title = name;
    document.documentElement.lang = lang;
    document.documentElement.dataset.mascota = mascot;
  }, [name, mascot, lang]);

  useEffect(() => {
    const unlock = () => {
      void audioCtxRef.current?.resume();
    };
    window.addEventListener("pointerdown", unlock);
    return () => window.removeEventListener("pointerdown", unlock);
  }, []);

  useEffect(() => {
    busyRef.current = busy;
  }, [busy]);

  useEffect(() => {
    let cancel = false;
    const loadChats = async () => {
      try {
        const response = await fetch("/api/chats");
        const data = (await response.json()) as { chats?: ChatSummary[] };
        if (cancel) return;
        const list = Array.isArray(data.chats) ? data.chats : [];
        setChats(list);
        const first = list[0];
        if (!first || chatReady.current) return;
        const fullResponse = await fetch(`/api/chats/${first.id}`);
        if (!fullResponse.ok || cancel || chatReady.current) return;
        const full = (await fullResponse.json()) as {
          id?: string;
          titulo?: string;
          mensajes?: { role?: string; content?: string }[];
        };
        if (cancel || chatReady.current || !full.id) return;
        chatIdRef.current = full.id;
        setChatId(full.id);
        setChatTitle(full.titulo || "Nueva charla");
        setItems(itemsFrom(full.mensajes || []));
      } catch {
        // the list stays empty until the server answers
      }
    };
    void loadChats();
    return () => {
      cancel = true;
    };
  }, []);

  useEffect(() => {
    let cancel = false;
    fetch("/api/inicio")
      .then((response) => response.json())
      .then((data: { necesario?: boolean; version?: string; pcAjeno?: boolean; pcId?: string }) => {
        if (cancel) return;
        const mismatch = Boolean(data.pcAjeno);
        setPcMismatch(mismatch);
        setNeedsSetup(mismatch ? false : Boolean(data.necesario));
        if (data.version) setAppVersion(data.version);
        if (typeof data.pcId === "string" && data.pcId.trim()) setUserPcId(data.pcId.trim());
      })
      .catch(() => {
        if (!cancel) {
          setPcMismatch(false);
          setNeedsSetup(false);
        }
      });
    fetch("/api/health")
      .then((response) => response.json())
      .then((data: { version?: string; sistema?: OsInfo }) => {
        if (cancel) return;
        if (data.version) setAppVersion(data.version);
        if (data.sistema && typeof data.sistema === "object") {
          applyOs(data.sistema.id);
          setOsInfo(data.sistema);
        }
      })
      .catch(() => undefined);
    fetch("/api/identidad")
      .then((response) => response.json())
      .then((data: { mascota?: string; microfono?: string; camara?: string; sensibilidad?: string; umbralActivacion?: string; idioma?: string; mudo?: string; isla?: string; animacionesIsla?: string; inicio?: string; alertaTareas?: string; pcId?: string; registroPcId?: string }) => {
        if (cancel) return;
        setMascot(asMascot(data.mascota));
        setDeviceId(!data.microfono || data.microfono === "default" ? "" : data.microfono);
        setCameraId(!data.camara || data.camara === "default" ? "" : data.camara);
        setSensitivity(asSensitivity(data.sensibilidad));
        setWakeThreshold(asWakeThreshold(data.umbralActivacion));
        setLang(asLang(data.idioma));
        setIslandOn(data.isla !== "no");
        setIslandContextAnimationsOn(data.animacionesIsla !== "no");
        setTasksAlertOn(data.alertaTareas !== "no");
        setStartupOn(data.inicio === "si");
        const id = String(data.pcId || data.registroPcId || "").trim();
        if (id) setUserPcId(id);
        const muted = data.mudo === "si";
        micMutedRef.current = muted;
        setMicMuted(muted);
        setPrefsReady(true);
      })
      .catch(() => {
        if (!cancel) setPrefsReady(true);
      });
    fetch("/api/claves")
      .then((response) => response.json())
      .then((data: {
        gemini?: string;
        openai?: string;
        activa?: string;
        lista?: boolean;
        modeloGemini?: string;
        modeloOpenai?: string;
        voz?: string;
        genero?: string;
        vozGemini?: string;
        vozOpenai?: string;
        oido?: string;
        modeloLlamada?: string;
        modeloLlamadaOpenai?: string;
        anthropic?: string;
        modeloAnthropic?: string;
        servidorUrl?: string;
        servidorClave?: string;
        servidorModelo?: string;
        servidorTipo?: string;
        servidorNombre?: string;
        opciones?: { gemini?: unknown; openai?: unknown; anthropic?: unknown; servidorTipos?: unknown; voces?: unknown; vocesGemini?: unknown; vocesOpenai?: unknown; oido?: unknown; llamada?: unknown; llamadaOpenai?: unknown };
      }) => {
        if (cancel) return;
        takeCloudKeys(data);
        setAnthropicModels((current) => modelList(data.opciones?.anthropic, current));
        setServerKinds((current) => modelList(data.opciones?.servidorTipos, current));
        const gemini = data.gemini || "";
        const openai = data.openai || "";
        const activa = asProvider(data.activa);
        setGeminiKey(gemini);
        setOpenaiKey(openai);
        setProvider(activa);
        if (activa !== "ninguna") setIntelTab(activa);
        if (data.modeloGemini) setGeminiModel(data.modeloGemini);
        if (data.modeloOpenai) setOpenaiModel(data.modeloOpenai);
        if (data.voz) setVoiceId(data.voz);
        if (data.genero === "mujer" || data.genero === "hombre") setGender(data.genero);
        if (data.vozGemini) setVoiceGemini(data.vozGemini);
        if (data.vozOpenai) setVoiceOpenai(data.vozOpenai);
        if (data.oido) setHearing(data.oido);
        setGeminiModels((current) => modelList(data.opciones?.gemini, current));
        setOpenaiModels((current) => modelList(data.opciones?.openai, current));
        setGeminiVoices((current) => speechList(data.opciones?.vocesGemini, current));
        setOpenaiVoices((current) => speechList(data.opciones?.vocesOpenai, current));
        setCallModels((current) => modelList(data.opciones?.llamada, current));
        setOpenaiCallModels((current) => modelList(data.opciones?.llamadaOpenai, current));
        if (data.modeloLlamada) setCallModel(data.modeloLlamada);
        if (data.modeloLlamadaOpenai) setOpenaiCallModel(data.modeloLlamadaOpenai);
        setKeysReady(Boolean(data.lista));
      })
      .catch(() => {
        if (!cancel) setKeysReady(false);
      });
    return () => {
      cancel = true;
    };
  }, []);

  const controlsRef = useRef<{ test: () => Promise<void> }>({
    test: async () => setHeard(STR[langRef.current].micNotReady),
  });

  useEffect(() => {
    if (!settingsOpen || settingsTab !== "assistant") return;
    if (!navigator.mediaDevices?.getUserMedia) {
      setCamError(STR[langRef.current].camDenied);
      return;
    }
    let cancel = false;
    let stream: MediaStream | null = null;
    const video: MediaTrackConstraints = {};
    if (cameraId) video.deviceId = { exact: cameraId };
    void navigator.mediaDevices
      .getUserMedia({ audio: false, video: cameraId ? video : true })
      .then(async (opened) => {
        if (cancel) {
          opened.getTracks().forEach((track) => track.stop());
          return;
        }
        stream = opened;
        const node = camVideoRef.current;
        if (node) {
          node.srcObject = opened;
          await node.play().catch(() => undefined);
        }
        const listed = await navigator.mediaDevices.enumerateDevices();
        if (cancel) return;
        const copy = STR[langRef.current];
        const found = listed
          .filter((item) => item.kind === "videoinput" && item.deviceId)
          .map((item, index) => ({
            deviceId: item.deviceId,
            label: item.label || `${copy.camNumber} ${index + 1}`,
          }));
        setCameras(found);
        setCamError(found.length ? "" : copy.camEmpty);
      })
      .catch(() => {
        if (!cancel) setCamError(STR[langRef.current].camDenied);
      });
    return () => {
      cancel = true;
      stream?.getTracks().forEach((track) => track.stop());
      const node = camVideoRef.current;
      if (node) node.srcObject = null;
    };
  }, [settingsOpen, settingsTab, cameraId, camTry]);

  useEffect(() => {
    if (!navigator.mediaDevices?.getUserMedia) {
      setMic("unsupported");
      return;
    }

    let alive = true;
    let stream: MediaStream | null = null;
    let audioCtx: AudioContext | null = null;
    let processor: ScriptProcessorNode | null = null;
    let lastPaint = 0;
    let testing = false;
    let wake: WebSocket | null = null;
    let wakeFor = "";
    let wakeRetry = 0;
    let opening = false;
    if (!prefsReady || needsSetup !== false || pcMismatchRef.current) return;

    const downsample = (input: Float32Array, fromRate: number) => {
      const ratio = fromRate / 16000;
      const length = Math.max(1, Math.floor(input.length / ratio));
      const pcm = new Int16Array(length);
      for (let index = 0; index < length; index += 1) {
        const pos = index * ratio;
        const at = Math.floor(pos);
        const next = input[at + 1] ?? input[at] ?? 0;
        const value = (input[at] ?? 0) + (next - (input[at] ?? 0)) * (pos - at);
        const clamped = Math.max(-1, Math.min(1, value));
        pcm[index] = clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff;
      }
      return pcm;
    };

    const audio: MediaTrackConstraints = { echoCancellation: true, noiseSuppression: true, autoGainControl: true };
    if (deviceId) audio.deviceId = { exact: deviceId };

    const stopMic = () => {
      wake?.close();
      wake = null;
      wakeSocket.current?.close();
      wakeSocket.current = null;
      if (processor) {
        processor.onaudioprocess = null;
        processor.disconnect();
        processor = null;
      }
      stream?.getTracks().forEach((track) => track.stop());
      stream = null;
      micAnalyser.current = null;
      setLevel(0);
      voiceNow.current = { who: "", bars: [] };
      void window.pywebview?.api?.nivel?.("", [0, 0, 0, 0, 0, 0, 0, 0, 0]);
    };

    const openMic = () => {
      if (!alive || stream || opening || micMutedRef.current) return;
      opening = true;
    navigator.mediaDevices
      .getUserMedia({ audio, video: false })
      .then((opened) => {
        if (!alive || micMutedRef.current) {
          opened.getTracks().forEach((track) => track.stop());
          return;
        }
        stream = opened;
        setMic("on");
        setMicError("");
        void navigator.mediaDevices.enumerateDevices().then((listed) => {
          if (!alive) return;
          const inputs = listed.filter((item) => item.kind === "audioinput" && item.deviceId);
          setDevices(
            inputs.map((item, index) => ({
              deviceId: item.deviceId,
              label: item.label || `${STR[langRef.current].micNumber} ${index + 1}`,
            })),
          );
        });
        const Ctx = window.AudioContext || (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
        if (!Ctx) {
          setMic("unsupported");
          return;
        }
        if (!audioCtx || audioCtx.state === "closed") {
          audioCtx = new Ctx();
          audioCtxRef.current = audioCtx;
        }
        void audioCtx.resume();
        const source = audioCtx.createMediaStreamSource(opened);
        const analyser = audioCtx.createAnalyser();
        analyser.fftSize = 1024;
        analyser.smoothingTimeConstant = 0.6;
        source.connect(analyser);
        micAnalyser.current = analyser;
        const samples = new Uint8Array(analyser.fftSize);
        const rate = audioCtx.sampleRate;

        const micBins = new Uint8Array(512);
        const aiBins = new Uint8Array(512);
        let heldWho: CallWho = "";
        let heldAt = 0;
        let sentAt = 0;
        const sampleVoice = (now: number) => {
          const micBars = voiceBands(analyser, micBins);
          const aiBars = voiceBands(aiAnalyser.current, aiBins);
          const queued = Boolean(audioCtx && playAt.current > audioCtx.currentTime + 0.05);
          const micTalk = Math.max(...micBars) > 0.2;
          const aiTalk = Math.max(...aiBars) > 0.06 || queued;
          let who: CallWho = aiTalk ? "ia" : micTalk ? "yo" : "";
          if (who) {
            heldWho = who;
            heldAt = now;
            if (who === "yo") userVoiceAt.current = now;
          } else if (now - heldAt < 450) {
            who = heldWho;
          }
          const bars = who === "ia" ? aiBars : who === "yo" ? micBars : micBars.map(() => 0);
          voiceNow.current = { who, bars };
          if (mascotRef.current === "atlas") setNovaLevel(who ? Math.min(1, Math.max(...bars) * 1.2) : 0);
          if (who !== callWhoRef.current) {
            callWhoRef.current = who;
            setCallWho(who);
          }
          if (now - sentAt < 50) return;
          sentAt = now;
          void window.pywebview?.api?.nivel?.(who, bars.map((value) => Math.round(value * 100) / 100));
        };

        processor = audioCtx.createScriptProcessor(2048, 1, 1);
        const mute = audioCtx.createGain();
        mute.gain.value = 0;
        source.connect(processor);
        processor.connect(mute);
        mute.connect(audioCtx.destination);
        let bargeLoud = 0;
        let bargeQuiet = 0;
        let bargeMark = 0;
        let lastAiSound = 0;
        let echoFloor = 0.008;
        let micPaused = false;
        const heldPcm: Int16Array[] = [];
        const matchEcho = (mic: Float32Array, frameStart: number) => {
          const ref = playRef.current;
          const none = { score: 0, residual: 0, refEnergy: 0, cleaned: mic };
          if (!ref.armed || !ref.data.length) return none;
          const step = 8;
          let micEnergy = 0;
          for (let index = 0; index < mic.length; index += step) micEnergy += mic[index] * mic[index];
          if (micEnergy < 1e-5) return none;
          const maxDelay = Math.floor(rate * 0.2);
          const coarse = Math.max(1, Math.floor(rate * 0.004));
          let best = 0;
          let bestDelay = 0;
          let bestDot = 0;
          let bestRef = 0;
          let loudRef = 0;
          const scoreAt = (delay: number) => {
            const base = frameStart - delay - ref.origin;
            let dot = 0;
            let refEnergy = 0;
            for (let index = 0; index < mic.length; index += step) {
              const at = base + index;
              const sample = at >= 0 && at < ref.data.length ? ref.data[at] : 0;
              dot += mic[index] * sample;
              refEnergy += sample * sample;
            }
            if (refEnergy > loudRef) loudRef = refEnergy;
            if (refEnergy < 1e-5 || dot <= 0) return;
            const score = dot / Math.sqrt(micEnergy * refEnergy);
            if (score > best) {
              best = score;
              bestDelay = delay;
              bestDot = dot;
              bestRef = refEnergy;
            }
          };
          for (let delay = 0; delay <= maxDelay; delay += coarse) scoreAt(delay);
          const fine = Math.max(1, Math.floor(rate * 0.001));
          for (let delay = Math.max(0, bestDelay - coarse); delay <= Math.min(maxDelay, bestDelay + coarse); delay += fine) scoreAt(delay);
          if (best < 0.32 || bestRef < 1e-5) return { score: best, residual: 0, refEnergy: loudRef, cleaned: mic };
          const gain = Math.max(0, Math.min(2.5, bestDot / bestRef));
          const cleaned = new Float32Array(mic.length);
          const base = frameStart - bestDelay - ref.origin;
          let rest = 0;
          for (let index = 0; index < mic.length; index += 1) {
            const at = base + index;
            const sample = at >= 0 && at < ref.data.length ? ref.data[at] : 0;
            let value = mic[index] - gain * sample;
            if (value > 1) value = 1;
            else if (value < -1) value = -1;
            cleaned[index] = value;
            rest += value * value;
          }
          return { score: best, residual: Math.sqrt(rest / mic.length), refEnergy: loudRef, cleaned };
        };
        processor.onaudioprocess = (event) => {
          if (!alive || micMutedRef.current) return;
          const input = event.inputBuffer.getChannelData(0);
          const copy = new Float32Array(input.length);
          copy.set(input);
          let sum = 0;
          for (let index = 0; index < copy.length; index += 1) sum += copy[index] * copy[index];
          const rms = Math.sqrt(sum / copy.length);
          const now = performance.now();
          if (now - lastPaint > 80) {
            lastPaint = now;
            setLevel(Math.min(1, rms * 5));
            if (!callRef.current && mascotRef.current === "atlas") setNovaLevel(Math.min(1, rms * 5));
          }
          if (callRef.current) sampleVoice(now);
          const socket = callSocket.current;
          if (callRef.current && !alertHold.current && socket && socket.readyState === WebSocket.OPEN) {
            const aiPlaying = Boolean(audioCtx && playAt.current > audioCtx.currentTime + 0.05);
            if (aiPlaying) lastAiSound = now;
            const echoWindow = aiPlaying || now - lastAiSound < 200;
            if (echoWindow && audioCtx) {
              const frameEnd = Math.floor(audioCtx.currentTime * rate);
              const echo = matchEcho(copy, frameEnd - copy.length);
              const cancelled = echo.score >= 0.15 && echo.refEnergy >= 0.01;
              const paused = callMicPause.current;
              if (cancelled) {
                copy.set(echo.cleaned);
                if (echo.score >= (paused ? 0.8 : 0.5)) echoFloor = echoFloor * 0.86 + echo.residual * 0.14;
              }
              const heard = cancelled ? echo.residual : rms;
              const gate = Math.max(paused ? 0.022 : 0.02, echoFloor * (paused ? 2.5 : 2.4));
              const person = paused ? heard > gate : cancelled && echo.score < 0.55 && heard > gate;
              const pause = echo.refEnergy < 0.01 && heard > gate;
              const step = bargeMark ? Math.min(90, now - bargeMark) : 46;
              bargeMark = now;
              if (person || pause) {
                bargeLoud += step;
                bargeQuiet = 0;
              } else if (bargeLoud > 0) {
                bargeQuiet += step;
                if (bargeQuiet > 120) {
                  bargeLoud = 0;
                  bargeQuiet = 0;
                }
              }
              const pcm = downsample(copy, rate);
              if (paused) {
                heldPcm.push(pcm);
                if (heldPcm.length > 10) heldPcm.shift();
              }
              if (bargeLoud >= (paused ? 160 : 90)) {
                stopPlayback();
                lastAiSound = 0;
                bargeLoud = 0;
                bargeQuiet = 0;
                echoFloor = 0.008;
                cutAudioUntil.current = now + 220;
                if (now - lastInterrupt.current > 350) {
                  lastInterrupt.current = now;
                  socket.send(JSON.stringify({ tipo: "interrumpir" }));
                }
                if (paused) {
                  for (const chunk of heldPcm) socket.send(chunk.buffer);
                  heldPcm.length = 0;
                  micPaused = false;
                  return;
                }
                socket.send(pcm.buffer);
                return;
              }
              if (paused) {
                if (!micPaused) {
                  micPaused = true;
                  socket.send(JSON.stringify({ tipo: "pausa_mic" }));
                }
                return;
              }
              if (!cancelled && aiPlaying && echo.refEnergy >= 0.02) {
                socket.send(new Int16Array(pcm.length).buffer);
                return;
              }
              socket.send(pcm.buffer);
              return;
            } else if (now - lastAiSound > 1000) {
              bargeLoud = 0;
              bargeQuiet = 0;
              echoFloor = 0.008;
            }
            micPaused = false;
            heldPcm.length = 0;
            socket.send(downsample(copy, rate).buffer);
            return;
          }
          bargeLoud = 0;
          bargeQuiet = 0;
          echoFloor = 0.008;
          feedWake(copy);
        };

        const openWake = () => {
          if (!window.pywebview) return;
          wakeFor = mascotRef.current;
          const socket = new WebSocket(`ws://${location.host}/ws/despertar?mascota=${wakeFor}&rate=${rate}&app=1`);
          socket.binaryType = "arraybuffer";
          socket.onmessage = (event) => {
            const data = JSON.parse(String(event.data)) as { nombre?: string };
            if (!data.nombre || data.nombre !== mascotRef.current) return;
            if (callRef.current || testing || needsSetupRef.current !== false || pcMismatchRef.current) return;
            startCallRef.current();
          };
          socket.onclose = () => {
            if (wake === socket) wake = null;
            if (wakeSocket.current === socket) wakeSocket.current = null;
          };
          wake = socket;
          wakeSocket.current = socket;
        };

        const feedWake = (input: Float32Array) => {
          if (!alive || callRef.current || needsSetupRef.current !== false || pcMismatchRef.current) return;
          if (wake && wakeFor !== mascotRef.current) {
            wake.close();
            wake = null;
          }
          if (!wake) {
            const now = performance.now();
            if (now - wakeRetry < 3000) return;
            wakeRetry = now;
            openWake();
            return;
          }
          if (wake.readyState !== WebSocket.OPEN) return;
          const pcm = new Int16Array(input.length);
          for (let index = 0; index < input.length; index += 1) {
            const value = Math.max(-1, Math.min(1, input[index]));
            pcm[index] = value < 0 ? value * 0x8000 : value * 0x7fff;
          }
          wake.send(pcm.buffer);
        };

        controlsRef.current.test = () =>
          new Promise((resolve) => {
            testing = true;
            setTesting(true);
            void audioCtx?.resume();
            setHeard(STR[langRef.current].testSpeak);
            let peak = 0;
            const measure = () => {
              analyser.getByteTimeDomainData(samples);
              let total = 0;
              for (let index = 0; index < samples.length; index += 1) {
                const sample = (samples[index] - 128) / 128;
                total += sample * sample;
              }
              peak = Math.max(peak, Math.sqrt(total / samples.length));
            };
            const timer = window.setInterval(measure, 80);
            window.setTimeout(() => {
              window.clearInterval(timer);
              measure();
              testing = false;
              setTesting(false);
              const percent = Math.round(Math.min(1, peak * 5) * 100);
              setHeard(
                peak < 0.02
                  ? fill(STR[langRef.current].noSound, { percent: String(percent) })
                  : fill(STR[langRef.current].heardLevel, { percent: String(percent) }),
              );
              resolve();
            }, 4000);
          });
      })
      .catch((error: unknown) => {
        if (!alive) return;
        setMic("denied");
        const copy = STR[langRef.current];
        const message = error instanceof Error ? error.message : copy.micDeniedShort;
        setMicError(
          deviceId
            ? fill(copy.micOpenFail, { error: message })
            : message,
        );
      })
      .finally(() => {
        opening = false;
      });
    };

    micGate.current = { stop: stopMic, start: openMic };
    if (!micMutedRef.current) openMic();

    return () => {
      alive = false;
      stopMic();
      micGate.current = { stop: () => {}, start: () => {} };
      audioCtxRef.current = null;
      aiAnalyser.current = null;
      void audioCtx?.close();
    };
  }, [prefsReady, deviceId, needsSetup, pcMismatch]);

  useEffect(() => {
    if (onCall) return;
    callWhoRef.current = "";
    voiceNow.current = { who: "", bars: [] };
    setCallWho("");
  }, [onCall]);

  const shownMood: Mood = onCall ? (mood === "idle" ? "listening" : mood) : mood;

  const basePose: Pose = onCall
    ? mood === "working"
      ? "working"
      : callWho === "ia" || (mood === "speaking" && callWho !== "yo")
        ? "talking"
        : "alert"
    : busy
      ? mood === "working"
        ? "working"
        : mood === "speaking"
          ? "writing"
          : "thinking"
      : "idle";

  useEffect(() => {
    if (mascot === "atlas") {
      setSleepy(false);
      setPlay("rest");
      return;
    }
    if (touching.current && basePose === "idle" && !talking) return;
    if (touching.current) {
      touching.current = false;
      window.clearTimeout(touchTimer.current);
    }
    setSleepy(false);
    setPlay("rest");
    if (basePose !== "idle" || talking) return;
    let timer = 0;
    let last: Play | "nap" = "rest";
    const rest = () => {
      setSleepy(false);
      setPlay("rest");
      timer = window.setTimeout(pick, IDLE_WAIT);
    };
    const pick = () => {
      const options = ACTIVITIES.filter((item) => item.id !== last);
      const next = options[Math.floor(Math.random() * options.length)];
      last = next.id;
      if (next.id === "nap") {
        setSleepy(true);
      } else {
        setPlay(next.id);
      }
      timer = window.setTimeout(rest, next.ms);
    };
    timer = window.setTimeout(pick, IDLE_WAIT);
    return () => window.clearTimeout(timer);
  }, [basePose, poke, talking, mascot]);

  useEffect(() => () => window.clearTimeout(touchTimer.current), []);

  useEffect(() => {
    const wake = () => setPoke((value) => value + 1);
    window.addEventListener("keydown", wake);
    window.addEventListener("pointerdown", wake);
    return () => {
      window.removeEventListener("keydown", wake);
      window.removeEventListener("pointerdown", wake);
    };
  }, []);

  function touchMascot() {
    if (mascot === "atlas" || basePose !== "idle" || talking) return;
    const options = ACTIVITIES.filter((item) => item.id !== "nap" && item.id !== lastTouch.current);
    const next = options[Math.floor(Math.random() * options.length)];
    if (!next || next.id === "nap") return;
    lastTouch.current = next.id;
    touching.current = true;
    setSleepy(false);
    setPlay(next.id);
    window.clearTimeout(touchTimer.current);
    touchTimer.current = window.setTimeout(() => {
      touching.current = false;
      setPlay("rest");
      setPoke((value) => value + 1);
    }, next.ms);
    setPoke((value) => value + 1);
  }

  const pose: Pose = talking ? "talking" : basePose === "idle" && sleepy ? "sleepy" : basePose;
  const t = STR[lang];
  const playText =
    play === "ball"
      ? t.playBall
      : play === "wander"
        ? t.playWander
        : play === "dance"
          ? t.playDance
          : play === "stretch"
            ? t.playStretch
            : play === "look"
              ? t.playLook
              : "";

  const status = onCall
    ? mood === "working"
      ? detail || t.working
      : callWho === "yo"
        ? t.hearing
        : callWho === "ia"
          ? t.talking
          : t.onCall
    : talking
      ? t.talking
      : busy
        ? mood === "working"
          ? detail || t.working
          : mood === "thinking"
            ? t.thinking
            : t.writing
          : mic === "denied"
            ? t.micDenied
          : mic === "unsupported"
            ? t.micUnsupported
            : micMuted
              ? fill(t.sayName, { name })
            : mic === "on"
              ? pose === "idle" && play !== "rest"
                ? fill(t.playWithName, { play: playText, name })
                : fill(t.sayName, { name })
              : t.openingMic;
  const liveStatus = keysReady === false && !onCall && !busy && !talking ? t.setupBanner : status;

  const replies = items.filter((item) => item.kind === "assistant" || item.kind === "error");
  const lastReply = replies.length > 0 ? (replies[replies.length - 1] as { id: string; kind: string; text: string }) : null;
  const toolsRunning = items.some((item) => item.kind === "tool" && item.tool.running);
  const canStop = busy || toolsRunning || talking || (onCall && (mood === "thinking" || mood === "working" || mood === "speaking"));
  const unread = chatOpen ? 0 : Math.max(0, replies.length - seen);

  useEffect(() => {
    if (chatOpen) setSeen(replies.length);
  }, [chatOpen, replies.length]);

  const islandNote = busy
    ? mood === "working"
      ? detail
      : mood === "speaking" && lastReply
        ? lastReply.text.replace(/\s+/g, " ").slice(-70)
        : ""
    : heard;

  muteRef.current = (apagado?: boolean) => {
    const next = typeof apagado === "boolean" ? apagado : !micMutedRef.current;
    micMutedRef.current = next;
    setMicMuted(next);
    if (next) micGate.current.stop();
    else micGate.current.start();
    void fetch("/api/identidad", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ mudo: next ? "si" : "no" }),
    });
  };

  const islandRef = useRef({ info: {}, sent: "" });
  const islandPose: Pose = !islandContextAnimationsOn && pose === "sleepy" ? "idle" : pose;
  islandRef.current.info = { pose: islandPose, status: liveStatus, note: islandNote, name, mascota: mascot, idioma: lang, llamada: onCall, voz: callWho, mudo: micMuted, animaciones: islandContextAnimationsOn };

  useEffect(() => {
    const flush = () => {
      const info = { ...islandRef.current.info, mudo: micMutedRef.current };
      islandRef.current.info = info;
      const text = JSON.stringify(info);
      if (text === islandRef.current.sent || !window.pywebview?.api?.estado) return;
      islandRef.current.sent = text;
      void window.pywebview.api.estado(info);
    };
    const timer = window.setInterval(flush, 250);
    window.__lunaCancelar = () => hangUpRef.current();
    window.__lunaMudo = (apagado?: boolean) => muteRef.current(apagado);
    window.__lunaLlamar = () => {
      if (micMutedRef.current) muteRef.current(false);
      startCallRef.current();
    };
    window.__lunaAvisar = () => {
      alertStamp.current += 1;
      alertHold.current = true;
      if (micMutedRef.current) muteRef.current(false);
      startCallRef.current();
    };
    window.__lunaArchivo = (rutas) => {
      const clean = (rutas || []).filter((item) => typeof item === "string" && item.trim());
      if (!clean.length) return;
      const copy = STR[langRef.current];
      const first = (clean[0].split(/[/\\]/).pop() || "").replace(/^\d+-/, "");
      const texto = clean.length > 1 ? fill(copy.dropAskMany, { count: String(clean.length) }) : fill(copy.dropAsk, { file: first });
      const socket = callSocket.current;
      if (callLive.current && socket?.readyState === WebSocket.OPEN) {
        socket.send(JSON.stringify({ tipo: "archivo", rutas: clean, texto }));
        return;
      }
      if (micRef.current !== "on" && micRef.current !== "starting") {
        rememberFiles(clean);
        setChatOpen(true);
        return;
      }
      void fetch("/api/archivo-isla", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ rutas: clean, texto }),
      })
        .then((response) => {
          if (!response.ok) throw new Error("archivo");
          if (micMutedRef.current) muteRef.current(false);
          startCallRef.current();
        })
        .catch(() => {
          rememberFiles(clean);
          setChatOpen(true);
        });
    };
    const islandOn = () => setIslandOn(true);
    window.addEventListener("dino-isla-on", islandOn);
    window.addEventListener("pywebviewready", flush);
    return () => {
      window.removeEventListener("dino-isla-on", islandOn);
      window.clearInterval(timer);
      window.__lunaCancelar = undefined;
      window.__lunaMudo = undefined;
      window.__lunaLlamar = undefined;
      window.__lunaAvisar = undefined;
      window.__lunaArchivo = undefined;
      window.removeEventListener("pywebviewready", flush);
    };
  }, []);

  const speechMouth = useRef<SpeechMouth>({ clip: 0, levels: [], step: 0.04, start: 0 });
  const speechBuf = useRef("");
  const speechGen = useRef(0);
  const speechOrder = useRef(0);

  useEffect(() => {
    let asking = false;
    const timer = window.setInterval(async () => {
      if (asking) return;
      asking = true;
      try {
        const response = await fetch(`/api/hablando?clip=${speechMouth.current.clip}`);
        const data = (await response.json()) as { hablando?: boolean; clip?: number; pos?: number; paso?: number; niveles?: number[] };
        if (data.clip && data.paso) {
          const start = performance.now() - (data.pos ?? 0) * 1000;
          if (data.niveles) speechMouth.current = { clip: data.clip, levels: data.niveles, step: data.paso, start };
          else if (data.clip === speechMouth.current.clip) speechMouth.current.start = start;
        } else if (speechMouth.current.levels.length) {
          speechMouth.current = { ...speechMouth.current, levels: [] };
        }
        if (performance.now() - hushAt.current < 500 && speechInflight.current === 0) {
          setTalking((current) => (current ? false : current));
          return;
        }
        const live = Boolean(data.hablando) || speechInflight.current > 0;
        setTalking((current) => (current === live ? current : live));
      } catch {
        // the server may be restarting; try again on the next tick
      } finally {
        asking = false;
      }
    }, 300);
    return () => window.clearInterval(timer);
  }, []);

  function hush() {
    hushAt.current = performance.now();
    speechInflight.current = 0;
    setTalking(false);
    const epoca = speechGen.current;
    speechGen.current += 1;
    speechOrder.current = 0;
    speechBuf.current = "";
    void fetch("/api/callar", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ epoca }),
    });
  }

  function speechPlain(text: string) {
    return text
      .replace(/<script[\s\S]*?<\/script>/gi, " ")
      .replace(/<style[\s\S]*?<\/style>/gi, " ")
      .replace(/<br\s*\/?>/gi, ". ")
      .replace(/<\/(p|div|h[1-6]|li|tr|blockquote|table)>/gi, ". ")
      .replace(/<[^>]+>/g, " ")
      .replace(/<[^>]*$/g, " ")
      .replace(/&nbsp;/gi, " ")
      .replace(/&amp;/gi, " y ")
      .replace(/&lt;|&gt;|&quot;|&#39;|&apos;/gi, " ")
      .replace(/&#\d+;|&#x[0-9a-f]+;/gi, " ")
      .replace(/\*\*/g, "")
      .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, "$1")
      .replace(/https?:\/\/\S+/g, "")
      .replace(/`+/g, "")
      .replace(/\s+([.,;:!?…])/g, "$1")
      .replace(/\s+/g, " ")
      .replace(/(?:\.\s*){2,}/g, ". ")
      .trim();
  }

  function queueSpeech(extra: string, end: boolean) {
    const generation = speechGen.current;
    speechBuf.current += extra;
    let held = "";
    let raw = speechBuf.current;
    if (!end) {
      const open = raw.lastIndexOf("<");
      const close = raw.lastIndexOf(">");
      if (open > close) {
        held = raw.slice(open);
        raw = raw.slice(0, open);
      }
    }
    const chunks: string[] = [];
    let rest = speechPlain(raw);
    while (rest.trim()) {
      let cut = -1;
      for (let index = 0; index < rest.length; index += 1) {
        if (index >= 12 && /[.!?,;:\n]/.test(rest[index])) {
          cut = index + 1;
          break;
        }
      }
      if (cut < 0 && (end || (rest.length >= 28 && !held))) {
        if (end) cut = rest.length;
        else {
          const space = rest.lastIndexOf(" ", 28);
          cut = space >= 12 ? space : 28;
        }
      }
      if (cut < 0) break;
      const clean = rest.slice(0, cut).replace(/\s+/g, " ").trim();
      rest = rest.slice(cut).replace(/^\s+/, "");
      if (clean) chunks.push(clean);
    }
    if (speechGen.current !== generation) return;
    speechBuf.current = rest + held;
    for (const chunk of chunks) {
      const orden = speechOrder.current;
      speechOrder.current += 1;
      speechInflight.current += 1;
      setTalking(true);
      void fetch("/api/decir", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ texto: chunk, orden, epoca: generation }),
      }).finally(() => {
        if (speechGen.current !== generation) return;
        speechInflight.current = Math.max(0, speechInflight.current - 1);
      });
    }
  }

  function markToolsStopped() {
    callTools.current = 0;
    setItems((prev) =>
      prev.map((item) =>
        item.kind === "tool" && item.tool.running
          ? { ...item, tool: { ...item.tool, running: false, stderr: STR[langRef.current].toolStopped, exitCode: 130 } }
          : item,
      ),
    );
  }

  function stopWork() {
    void fetch("/api/parar", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ chat_id: chatIdRef.current }),
    });
    markToolsStopped();
  }

  function stop() {
    hush();
    abortRef.current?.abort();
    stopPlayback();
    setBusy(false);
    setDetail("");
    if (callRef.current) {
      modelBusy.current = false;
      setMood("listening");
      const socket = callSocket.current;
      if (socket && socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ tipo: "parar" }));
    }
    stopWork();
  }

  async function pullTitle(id: string, attempt = 0) {
    await new Promise((resolve) => window.setTimeout(resolve, 1200));
    try {
      const response = await fetch(`/api/chats/${id}`);
      if (!response.ok) return;
      const full = (await response.json()) as { titulo?: string };
      const titulo = full.titulo || "Nueva charla";
      if (titulo === "Nueva charla" && attempt < 3) {
        void pullTitle(id, attempt + 1);
        return;
      }
      if (chatIdRef.current === id) setChatTitle(titulo);
      setChats((prev) => prev.map((chat) => (chat.id === id ? { ...chat, titulo } : chat)));
    } catch {
      if (attempt < 3) void pullTitle(id, attempt + 1);
    }
  }

  function bumpChat(id: string) {
    if (!id) return;
    setChats((prev) => {
      const current = prev.find((chat) => chat.id === id);
      const titulo = current?.titulo || (id === chatIdRef.current ? chatTitle : "") || "Nueva charla";
      const next = [{ id, titulo, actualizado: new Date().toISOString() }, ...prev.filter((chat) => chat.id !== id)];
      return next.slice(0, 100);
    });
  }

  function startChat() {
    if (busyRef.current) return;
    chatReady.current = true;
    openTicket.current = "";
    const id = crypto.randomUUID();
    chatIdRef.current = id;
    setChatId(id);
    setChatTitle("Nueva charla");
    setItems([]);
  }

  async function openChat(id: string) {
    if (busyRef.current || id === chatIdRef.current) return;
    chatReady.current = true;
    const ticket = crypto.randomUUID();
    openTicket.current = ticket;
    const response = await fetch(`/api/chats/${id}`);
    if (!response.ok || openTicket.current !== ticket) return;
    const full = (await response.json()) as {
      id?: string;
      titulo?: string;
      mensajes?: { role?: string; content?: string }[];
    };
    if (!full.id || busyRef.current || openTicket.current !== ticket) return;
    chatIdRef.current = full.id;
    setChatId(full.id);
    setChatTitle(full.titulo || "Nueva charla");
    setItems(itemsFrom(full.mensajes || []));
  }

  const aiCamStream = useRef<MediaStream | null>(null);
  const aiCamVideo = useRef<HTMLVideoElement | null>(null);

  function stopAiCam() {
    const held = [aiCamStream.current, aiCamVideo.current?.srcObject];
    for (const item of held) {
      if (!(item instanceof MediaStream)) continue;
      item.getTracks().forEach((track) => {
        if (track.readyState !== "ended") track.stop();
      });
    }
    aiCamStream.current = null;
    const video = aiCamVideo.current;
    aiCamVideo.current = null;
    if (video) {
      video.srcObject = null;
      video.remove();
    }
  }

  async function ensureAiCam(fromCall: boolean) {
    const current = aiCamVideo.current;
    if (aiCamStream.current && current && current.videoWidth > 0) return current;
    stopAiCam();
    const chosen = cameraIdRef.current;
    const videoConstraints: MediaTrackConstraints = {};
    if (chosen) videoConstraints.deviceId = { exact: chosen };
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: false,
      video: chosen ? videoConstraints : true,
    });
    if (fromCall && !callRef.current) {
      stream.getTracks().forEach((track) => track.stop());
      throw new Error("colgada");
    }
    const video = document.createElement("video");
    video.muted = true;
    video.autoplay = true;
    video.playsInline = true;
    video.setAttribute("aria-hidden", "true");
    // Tiene que estar en la página: si no, el visor pinta un cuadro negro y la IA no ve nada.
    video.style.cssText = "position:fixed;left:0;top:0;width:160px;height:120px;opacity:0.02;pointer-events:none;z-index:-1";
    document.body.appendChild(video);
    video.srcObject = stream;
    aiCamVideo.current = video;
    aiCamStream.current = stream;
    await video.play();
    await new Promise<void>((resolve) => {
      const done = () => resolve();
      if (video.videoWidth > 0) done();
      else video.onloadeddata = done;
      window.setTimeout(done, 1200);
    });
    return video;
  }

  async function runCamera(token: string, accion: string, fromCall = false) {
    const post = async (blob: Blob | null, estado: string) => {
      const body = new FormData();
      body.append("id", token);
      body.append("estado", estado);
      if (blob) body.append("frame", blob, "frame.jpg");
      await fetch("/api/camara/frame", { method: "POST", body });
    };
    const paint = (video: HTMLVideoElement, keepDark: boolean) =>
      new Promise<Blob | null>((resolve) => {
        const width = video.videoWidth || 0;
        const height = video.videoHeight || 0;
        if (!width || !height) {
          resolve(null);
          return;
        }
        const scale = Math.min(1, 960 / width);
        const canvas = document.createElement("canvas");
        canvas.width = Math.max(1, Math.round(width * scale));
        canvas.height = Math.max(1, Math.round(height * scale));
        const ctx = canvas.getContext("2d");
        if (!ctx) {
          resolve(null);
          return;
        }
        ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
        const probe = document.createElement("canvas");
        probe.width = 24;
        probe.height = 18;
        const probeCtx = probe.getContext("2d");
        probeCtx?.drawImage(canvas, 0, 0, probe.width, probe.height);
        const pixels = probeCtx?.getImageData(0, 0, probe.width, probe.height).data;
        if (pixels) {
          let sum = 0;
          for (let i = 0; i < pixels.length; i += 4) sum += pixels[i] + pixels[i + 1] + pixels[i + 2];
          const lit = sum / (pixels.length / 4) > 18;
          if (!lit && !keepDark) {
            resolve(null);
            return;
          }
        }
        canvas.toBlob((blob) => resolve(blob), "image/jpeg", 0.82);
      });
    const grab = async (video: HTMLVideoElement) => {
      for (let attempt = 0; attempt < 8; attempt += 1) {
        await new Promise<void>((resolve) => {
          if (typeof video.requestVideoFrameCallback === "function") video.requestVideoFrameCallback(() => resolve());
          else window.setTimeout(resolve, 180);
        });
        const last = attempt === 7;
        const blob = await paint(video, last);
        if (blob) return blob;
        if (!last) await new Promise((resolve) => window.setTimeout(resolve, 180));
      }
      return null;
    };
    if (accion === "apagar" || (fromCall && !callRef.current)) {
      stopAiCam();
      await post(null, "apagada");
      return;
    }
    try {
      const video = await ensureAiCam(fromCall);
      if (fromCall && !callRef.current) {
        stopAiCam();
        await post(null, "apagada");
        return;
      }
      if (accion === "prender") {
        await post(null, "prendida");
        return;
      }
      const blob = await grab(video);
      await post(blob, blob ? "mirando" : "error");
    } catch {
      await post(null, "error");
    }
  }

  async function send(text: string, speak = false) {
    const clean = text.trim();
    if (!clean || busy) return;
    chatReady.current = true;
    const origin = chatIdRef.current;
    const keep = (update: (prev: Item[]) => Item[]) => {
      setItems((prev) => (chatIdRef.current === origin ? update(prev) : prev));
    };
    hush();
    void window.pywebview?.api?.calmar?.(true);
    const nextItems: Item[] = [...items, { kind: "user", id: crypto.randomUUID(), text: clean }];
    setItems(nextItems);
    setDraft("");
    bumpChat(origin);
    setBusy(true);
    setMood("thinking");
    setDetail("");
    if (box.current) box.current.style.height = "auto";
    const controller = new AbortController();
    abortRef.current = controller;
    let liveId = "";

    const appendDelta = (piece: string) => {
      if (!piece || chatIdRef.current !== origin) return;
      if (speak) queueSpeech(piece, false);
      setMood("speaking");
      setDetail("");
      if (!liveId) {
        liveId = crypto.randomUUID();
        const id = liveId;
        keep((prev) => [...prev, { kind: "assistant", id, text: piece, mascota: mascotRef.current }]);
        return;
      }
      const id = liveId;
      keep((prev) =>
        prev.map((item) =>
          item.kind === "assistant" && item.id === id ? { ...item, text: item.text + piece } : item,
        ),
      );
    };

    try {
      const response = await fetch("/api/chat", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        signal: controller.signal,
        body: JSON.stringify({
          session_id: origin,
          chat_id: origin,
          messages: historyFrom(nextItems),
        }),
      });
      if (!response.ok) {
        throw new Error(STR[langRef.current].chatStartFail);
      }
      await readSse(response, (event, data) => {
        if (event === "status") {
          const state = textOf(data, "state") as Mood;
          if (state === "idle" || state === "thinking" || state === "working" || state === "speaking") {
            setMood(state);
          }
          const nextDetail = textOf(data, "detail");
          if (nextDetail) setDetail(nextDetail);
        } else if (event === "delta") {
          appendDelta(textOf(data, "text"));
        } else if (event === "narration") {
          liveId = "";
          setMood("speaking");
          keep((prev) => [...prev, { kind: "narration", id: crypto.randomUUID(), text: textOf(data, "text"), mascota: mascotRef.current }]);
        } else if (event === "camara") {
          const token = textOf(data, "id");
          if (token) void runCamera(token, textOf(data, "accion") || "mirar");
        } else if (event === "tool") {
          liveId = "";
          setMood("working");
          setDetail(textOf(data, "explanation"));
          const tool: ToolState = {
            id: textOf(data, "id"),
            command: textOf(data, "command"),
            explanation: textOf(data, "explanation"),
            cwd: textOf(data, "cwd"),
            running: true,
          };
          keep((prev) => [...prev, { kind: "tool", id: tool.id, tool }]);
        } else if (event === "tool_result") {
          const id = textOf(data, "id");
          keep((prev) =>
            prev.map((item) =>
              item.kind === "tool" && item.id === id
                ? {
                    ...item,
                    tool: {
                      ...item.tool,
                      running: false,
                      stdout: textOf(data, "stdout"),
                      stderr: textOf(data, "stderr"),
                      exitCode: typeof data.exit_code === "number" ? data.exit_code : 1,
                    },
                  }
                : item,
            ),
          );
        } else if (event === "message") {
          liveId = "";
          setMood("speaking");
          setDetail("");
          if (speak) queueSpeech(textOf(data, "text"), true);
          keep((prev) => [...prev, { kind: "assistant", id: crypto.randomUUID(), text: textOf(data, "text"), mascota: mascotRef.current }]);
        } else if (event === "chat") {
          const titulo = textOf(data, "titulo") || "Nueva charla";
          const id = textOf(data, "id") || origin;
          if (chatIdRef.current === origin) setChatTitle(titulo);
          setChats((prev) => [{ id, titulo, actualizado: new Date().toISOString() }, ...prev.filter((chat) => chat.id !== id)].slice(0, 100));
          if (titulo === "Nueva charla") void pullTitle(id);
        } else if (event === "error") {
          keep((prev) => [...prev, { kind: "error", id: crypto.randomUUID(), text: providerError(data, langRef.current) }]);
        } else if (event === "done") {
          if (speak) queueSpeech("", true);
          setBusy(false);
          setMood("idle");
          setDetail("");
        }
      }, STR[langRef.current].sseFail);
    } catch (error) {
      const aborted = error instanceof DOMException && error.name === "AbortError";
      if (aborted) hush();
      if (!aborted) {
        const message = error instanceof Error ? error.message : STR[langRef.current].chatFail;
        keep((prev) => [...prev, { kind: "error", id: crypto.randomUUID(), text: message }]);
      }
    } finally {
      abortRef.current = null;
      setBusy(false);
      setMood("idle");
      setDetail("");
      box.current?.focus();
    }
  }

  sendRef.current = send;

  function clearPlayRef() {
    const ref = playRef.current;
    ref.data.fill(0);
    ref.origin = 0;
    ref.armed = false;
  }

  function notePlayback(ctx: AudioContext, channel: Float32Array, startTime: number) {
    const sampleRate = ctx.sampleRate;
    const ref = playRef.current;
    const start = Math.max(0, Math.floor(startTime * sampleRate));
    if (!ref.armed || ref.rate !== sampleRate) {
      ref.rate = sampleRate;
      ref.data = new Float32Array(Math.ceil(sampleRate * 3));
      ref.origin = Math.max(0, start - Math.floor(sampleRate * 0.25));
      ref.armed = true;
    }
    const count = Math.max(0, Math.round((channel.length * sampleRate) / 24000));
    const end = start + count;
    const span = ref.data.length;
    if (end > ref.origin + span) {
      const shift = end - span - ref.origin;
      if (shift >= span) ref.data.fill(0);
      else {
        ref.data.copyWithin(0, shift);
        ref.data.fill(0, span - shift);
      }
      ref.origin += shift;
    }
    for (let index = 0; index < count; index += 1) {
      const at = start + index - ref.origin;
      if (at < 0 || at >= span) continue;
      const pos = (index * 24000) / sampleRate;
      const left = Math.floor(pos);
      const frac = pos - left;
      const a = channel[left] ?? 0;
      const b = channel[Math.min(channel.length - 1, left + 1)] ?? a;
      ref.data[at] = a + (b - a) * frac;
    }
  }

  function stopPlayback() {
    for (const node of playNodes.current) {
      try {
        node.stop();
      } catch {
        // the buffer already finished
      }
    }
    playNodes.current = [];
    playAt.current = 0;
    clearPlayRef();
  }

  function playCallAudio(buffer: ArrayBuffer) {
    if (performance.now() < cutAudioUntil.current) return;
    const ctx = audioCtxRef.current;
    if (!ctx || !buffer.byteLength) return;
    void ctx.resume();
    const bytes = buffer.byteLength - (buffer.byteLength % 2);
    if (!bytes) return;
    const pcm = new Int16Array(buffer, 0, bytes / 2);
    const audio = ctx.createBuffer(1, pcm.length, 24000);
    const channel = audio.getChannelData(0);
    for (let index = 0; index < pcm.length; index += 1) channel[index] = pcm[index] / 32768;
    const source = ctx.createBufferSource();
    source.buffer = audio;
    let out = aiAnalyser.current;
    if (!out || out.context !== ctx) {
      out = ctx.createAnalyser();
      out.fftSize = 1024;
      out.smoothingTimeConstant = 0.6;
      out.connect(ctx.destination);
      aiAnalyser.current = out;
    }
    source.connect(out);
    const now = ctx.currentTime;
    const startAt = playAt.current < now + 0.04 ? now + 0.04 : playAt.current;
    source.start(startAt);
    notePlayback(ctx, channel, startAt);
    playAt.current = startAt + audio.duration;
    playNodes.current.push(source);
    source.onended = () => {
      playNodes.current = playNodes.current.filter((item) => item !== source);
    };
    setMood("speaking");
  }

  function rememberLive(kind: "user" | "assistant", text: string) {
    const clean = text.trim();
    if (!clean) return;
    const prev = saidLive.current[kind];
    if (!prev || clean.startsWith(prev)) {
      saidLive.current[kind] = clean;
      return;
    }
    if (prev.endsWith(clean)) return;
    saidLive.current[kind] = `${prev} ${clean}`;
  }

  function unsaidLive(kind: "user" | "assistant", text: string) {
    const prev = saidLive.current[kind];
    const clean = text.trim();
    if (prev && clean.startsWith(prev)) return clean.slice(prev.length).trim();
    return clean;
  }

  function sameUtterance(a: string, b: string) {
  const norm = (value: string) => value
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .replace(/[^\p{L}\p{N}\s]/gu, "")
    .replace(/\s+/g, " ")
    .trim();
  const left = norm(a);
  const right = norm(b);
  if (!left || !right) return false;
  return left === right || left.startsWith(right) || right.startsWith(left);
}

  function pushLive(kind: "user" | "assistant", piece: string, finished: boolean) {
    const raw = piece.trim();
    if (!raw && !finished) return;
    if (kind === "user" && raw) {
      liveKind.current = "user";
      setItems((prev) => {
        let next = prev;
        const last = next[next.length - 1];
        if (last && last.kind === "user" && sameUtterance(last.text, raw)) {
          next = next.slice(0, -1);
          const older = next[next.length - 1];
          if (older && older.kind === "user" && sameUtterance(older.text, raw)) next = next.slice(0, -1);
        }
        return [...next, { kind: "user", id: crypto.randomUUID(), text: raw }];
      });
      if (finished) {
        rememberLive("user", raw);
        userLiveId.current = "";
      }
      return;
    }
    const idRef = kind === "user" ? userLiveId : modelLiveId;
    const otherRef = kind === "user" ? modelLiveId : userLiveId;
    setItems((prev) => {
      let next = prev;
      if (raw && liveKind.current && liveKind.current !== kind) {
        const otherId = otherRef.current;
        otherRef.current = "";
        if (otherId) {
          const other = next.find((item) => item.id === otherId);
          if (other && (other.kind === "user" || other.kind === "assistant")) rememberLive(other.kind, other.text);
        }
      }
      if (raw) liveKind.current = kind;
      const text = raw ? unsaidLive(kind, raw) : "";
      const id = idRef.current;
      if (!id) {
        if (!text) return next;
        const created = crypto.randomUUID();
        idRef.current = created;
        next = [...next, kind === "assistant" ? { kind, id: created, text, mascota: mascotRef.current } : { kind, id: created, text }];
      } else {
        let splitFrom = "";
        next = next.map((item) => {
          if (item.id !== id || (item.kind !== "user" && item.kind !== "assistant")) return item;
          const current = item.text.trim();
          if (!text) return item;
          if (finished) return { ...item, text: raw || current };
          if (text.startsWith(current) || current.startsWith(text)) return { ...item, text: text.startsWith(current) ? text : current };
          if (/[.!?…]\s*$/.test(current)) {
            splitFrom = current;
            return item;
          }
          const gap = current && !text.startsWith(" ") ? " " : "";
          return { ...item, text: current + gap + text };
        });
        if (splitFrom) {
          rememberLive(kind, splitFrom);
          const open = unsaidLive(kind, text);
          if (open) {
            const created = crypto.randomUUID();
            idRef.current = created;
            next = [...next, kind === "assistant" ? { kind, id: created, text: open, mascota: mascotRef.current } : { kind, id: created, text: open }];
          } else {
            idRef.current = "";
          }
        }
      }
      if (finished && idRef.current) {
        const open = next.find((item) => item.id === idRef.current);
        if (open && (open.kind === "user" || open.kind === "assistant")) rememberLive(open.kind, open.text);
        idRef.current = "";
      }
      return next;
    });
  }

  function watchQuiet() {
    window.clearInterval(quietTimer.current);
    modelBusy.current = false;
    quietSince.current = performance.now();
    quietTimer.current = window.setInterval(() => {
      if (!callRef.current) return;
      const ctx = audioCtxRef.current;
      const playing = Boolean(ctx && playAt.current > ctx.currentTime + 0.2);
      if (callTools.current > 0 || playing || modelBusy.current) {
        quietSince.current = 0;
        return;
      }
      if (!quietSince.current) quietSince.current = performance.now();
      if (performance.now() - quietSince.current >= 90_000) hangUpRef.current();
    }, 500);
  }

  function hangUp() {
    window.clearInterval(quietTimer.current);
    callLive.current = false;
    callDuplex.current = false;
    callMicPause.current = false;
    cutAudioUntil.current = 0;
    callTools.current = 0;
    modelBusy.current = false;
    const socket = callSocket.current;
    callRef.current = false;
    stopAiCam();
    alertStamp.current += 1;
    alertHold.current = false;
    setOnCall(false);
    setBusy(false);
    callSocket.current = null;
    if (socket) {
      if (socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ tipo: "colgar" }));
      if (socket.readyState === WebSocket.OPEN || socket.readyState === WebSocket.CONNECTING) socket.close();
    }
    hush();
    stopWork();
    stopPlayback();
    userLiveId.current = "";
    modelLiveId.current = "";
    liveKind.current = "";
    saidLive.current = { user: "", assistant: "" };
    setMood("idle");
    setDetail("");
  }

  hangUpRef.current = hangUp;

  function startCall() {
    if (needsSetupRef.current !== false || pcMismatchRef.current) return;
    if (callRef.current) {
      const pending = callSocket.current;
      const alive = pending && (pending.readyState === WebSocket.OPEN || pending.readyState === WebSocket.CONNECTING);
      if (callLive.current || alive) return;
      hangUpRef.current();
    }
    if (micMutedRef.current) muteRef.current(false);
    if (micRef.current === "starting") {
      if (micWaiting.current) return;
      micWaiting.current = true;
      setHeard(STR[langRef.current].micStarting);
      const began = performance.now();
      const timer = window.setInterval(() => {
        if (micRef.current === "starting" && performance.now() - began < 6000) return;
        window.clearInterval(timer);
        micWaiting.current = false;
        if (micRef.current === "starting") setHeard(STR[langRef.current].micNotReady);
        else startCallRef.current();
      }, 150);
      return;
    }
    if (micRef.current !== "on") {
      setHeard(micError || STR[langRef.current].micNotReady);
      return;
    }
    callRef.current = true;
    callLive.current = false;
    callDuplex.current = false;
    callMicPause.current = false;
    cutAudioUntil.current = 0;
    const active = providerRef.current;
    const hasCallKey =
      active === "local" ||
      (active === "openai" && openaiRef.current.trim()) ||
      (active === "gemini" && geminiRef.current.trim()) ||
      (active === "anthropic" && anthropicRef.current.trim()) ||
      (active === "servidor" && serverUrlRef.current.trim());
    if (!hasCallKey) {
      callRef.current = false;
      setChatOpen(true);
      setItems((prev) => [...prev, { kind: "error", id: crypto.randomUUID(), text: STR[langRef.current].errNeedKey }]);
      return;
    }
    void audioCtxRef.current?.resume();
    userLiveId.current = "";
    modelLiveId.current = "";
    liveKind.current = "";
    saidLive.current = { user: "", assistant: "" };
    setChatOpen(true);
    setOnCall(true);
    setMood("listening");
    setHeard("");
    const app = window.pywebview ? "&app=1" : "";
    const socket = new WebSocket(`ws://${location.host}/ws/llamada?chat=${encodeURIComponent(chatIdRef.current)}${app}`);
    socket.binaryType = "arraybuffer";
    callSocket.current = socket;
    socket.onmessage = (event) => {
      if (callSocket.current !== socket) {
        socket.close();
        return;
      }
      if (typeof event.data !== "string") {
        playCallAudio(event.data as ArrayBuffer);
        return;
      }
      const data = JSON.parse(String(event.data)) as Record<string, unknown>;
      const tipo = textOf(data, "tipo");
      if (tipo === "camara") {
        const token = textOf(data, "id");
        if (token) void runCamera(token, textOf(data, "accion") || "mirar", true);
      } else if (tipo === "listo") {
        callLive.current = true;
        callDuplex.current = Boolean(data.duplex);
        callMicPause.current = Boolean(data.micPausa);
        setMood("listening");
        if (data.espera) {
          alertHold.current = true;
          const stamp = alertStamp.current;
          window.setTimeout(() => {
            if (alertStamp.current === stamp) alertHold.current = false;
          }, 20000);
        } else {
          alertHold.current = false;
        }
        void playChime(audioCtxRef.current);
        setOnCall(true);
        watchQuiet();
      } else if (tipo === "voz" && textOf(data, "estado") === "respuesta") {
        const note = STR[langRef.current].callAnswering;
        setHeard(note);
        setMood("thinking");
        setChatOpen(true);
        setItems((prev) => {
          const status = { kind: "status" as const, id: VOICE_STATUS_ID, text: note };
          if (prev.some((item) => item.id === VOICE_STATUS_ID)) return prev.map((item) => (item.id === VOICE_STATUS_ID ? status : item));
          return [...prev, status];
        });
      } else if (tipo === "cargando" || (tipo === "voz" && textOf(data, "estado") !== "lista")) {
        setMood("thinking");
        const percent = String(Math.max(0, Math.min(100, Number(data.porcentaje || 0))));
        const note = fill(STR[langRef.current].callLoadingVoice, { percent });
        setHeard(note);
        setMood("thinking");
        setChatOpen(true);
        setItems((prev) => {
          const status = { kind: "status" as const, id: VOICE_STATUS_ID, text: note };
          if (prev.some((item) => item.id === VOICE_STATUS_ID)) return prev.map((item) => (item.id === VOICE_STATUS_ID ? status : item));
          return [...prev, status];
        });
      } else if (tipo === "voz") {
        setItems((prev) => prev.filter((item) => item.id !== VOICE_STATUS_ID));
        setHeard("");
      } else if (tipo === "micro") {
        alertStamp.current += 1;
        alertHold.current = false;
      } else if (tipo === "ocupada") {
        callLive.current = false;
        callRef.current = false;
        setOnCall(false);
        setMood("idle");
        setHeard(STR[langRef.current].callFail);
      } else if (tipo === "usuario") {
        if (textOf(data, "texto").trim()) {
          modelBusy.current = true;
          if (!alertHold.current) void window.pywebview?.api?.calmar?.(false);
        }
        if (data.final) bumpChat(chatIdRef.current);
        pushLive("user", textOf(data, "texto"), Boolean(data.final));
        setMood("listening");
      } else if (tipo === "pensando") {
        modelBusy.current = true;
        setMood("thinking");
      } else if (tipo === "reposo") {
        modelBusy.current = false;
        setMood("listening");
      }
      else if (tipo === "modelo") {
        const said = textOf(data, "texto");
        pushLive("assistant", said, Boolean(data.final));
        setMood("speaking");
        if (said.trim()) {
          setItems((prev) => prev.filter((item) => item.id !== VOICE_STATUS_ID));
          setHeard("");
        }
      } else if (tipo === "despedir") {
        const started = performance.now();
        let heard = false;
        const finish = () => {
          if (!callRef.current) return;
          const ctx = audioCtxRef.current;
          const left = ctx ? playAt.current - ctx.currentTime : 0;
          if (left > 0.2) heard = true;
          const elapsed = performance.now() - started;
          if (left > 0.2 && elapsed < 12000) {
            window.setTimeout(finish, 200);
            return;
          }
          if (!heard && elapsed < 1600) {
            window.setTimeout(finish, 200);
            return;
          }
          hangUpRef.current();
        };
        window.setTimeout(finish, 200);
      } else if (tipo === "corte") {
        stopPlayback();
        cutAudioUntil.current = performance.now() + 280;
        setMood("listening");
      } else if (tipo === "tool") {
        callTools.current += 1;
        modelBusy.current = true;
        setMood("working");
        setDetail(textOf(data, "explanation"));
        const tool: ToolState = {
          id: textOf(data, "id"),
          command: textOf(data, "command"),
          explanation: textOf(data, "explanation"),
          cwd: textOf(data, "cwd"),
          running: true,
        };
        setItems((prev) => [...prev, { kind: "tool", id: tool.id, tool }]);
      } else if (tipo === "tool_result") {
        callTools.current = Math.max(0, callTools.current - 1);
        modelBusy.current = true;
        const id = textOf(data, "id");
        setItems((prev) =>
          prev.map((item) =>
            item.kind === "tool" && item.id === id
              ? {
                  ...item,
                  tool: {
                    ...item.tool,
                    running: false,
                    stdout: textOf(data, "stdout"),
                    stderr: textOf(data, "stderr"),
                    exitCode: typeof data.exit_code === "number" ? data.exit_code : 1,
                  },
                }
              : item,
          ),
        );
        setMood("listening");
      } else if (tipo === "chat") {
        const titulo = textOf(data, "titulo") || "Nueva charla";
        const id = textOf(data, "id");
        if (id && chatIdRef.current === id) setChatTitle(titulo);
        if (id) {
          setChats((prev) => [{ id, titulo, actualizado: new Date().toISOString() }, ...prev.filter((chat) => chat.id !== id)].slice(0, 100));
        }
      } else if (tipo === "error") {
        const code = textOf(data, "code");
        const message = code === "voz" ? STR[langRef.current].callVoiceFail : textOf(data, "texto") || providerError(data, langRef.current);
        setItems((prev) => [...prev.filter((item) => item.id !== VOICE_STATUS_ID), { kind: "error", id: crypto.randomUUID(), text: message }]);
      }
    };
    socket.onerror = () => {
      if (callSocket.current !== socket) return;
      if (!callLive.current) setHeard(STR[langRef.current].callFail);
    };
    socket.onclose = () => {
      if (callSocket.current !== socket) return;
      const failed = !callLive.current;
      window.clearInterval(quietTimer.current);
      callLive.current = false;
      callDuplex.current = false;
    callMicPause.current = false;
      cutAudioUntil.current = 0;
      modelBusy.current = false;
      callSocket.current = null;
      callRef.current = false;
      stopAiCam();
      setOnCall(false);
      stopPlayback();
      setItems((prev) => prev.filter((item) => item.id !== VOICE_STATUS_ID));
      if (failed) setHeard(STR[langRef.current].callFail);
      if (callTools.current === 0) {
        setMood("idle");
        setDetail("");
      }
    };
  }

  startCallRef.current = startCall;

  async function pickMascot(next: MascotId) {
    setPickError("");
    if (next === mascot) return;
    try {
      const response = await fetch("/api/identidad", {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ mascota: next }),
      });
      const data = (await response.json()) as { mascota?: string; detail?: string };
      if (!response.ok || !data.mascota) {
        setPickError(typeof data.detail === "string" ? data.detail : STR[lang].pickError);
        return;
      }
      setMascot(asMascot(data.mascota));
    } catch {
      setPickError(STR[lang].pickError);
    }
  }

  function rememberFiles(paths: string[]) {
    setFiles((prev) => {
      const known = new Set(prev.map((file) => file.path));
      const next = [...prev];
      for (const path of paths) {
        const clean = path.trim();
        if (!clean || known.has(clean)) continue;
        known.add(clean);
        const parts = clean.split(/[/\\]/);
        next.push({ id: crypto.randomUUID(), name: parts[parts.length - 1] || clean, path: clean });
      }
      return next;
    });
  }

  async function attachFiles() {
    setAttachNote("");
    const native = window.pywebview?.api?.elegir_archivos;
    if (native) {
      const picked = await native();
      if (picked?.length) rememberFiles(picked);
      return;
    }
    fileInput.current?.click();
  }

  async function uploadFiles(list: FileList) {
    setAttachNote("");
    for (const file of Array.from(list)) {
      const body = new FormData();
      body.append("file", file, file.name);
      try {
        const response = await fetch("/api/adjuntar", { method: "POST", body });
        const data = (await response.json()) as { ruta?: string; detail?: string };
        if (!response.ok || !data.ruta) {
          setAttachNote(typeof data.detail === "string" ? data.detail : STR[lang].attachFail);
          continue;
        }
        rememberFiles([data.ruta]);
      } catch {
        setAttachNote(STR[lang].attachFail);
      }
    }
  }

  function outgoing(text: string) {
    const clean = text.trim();
    if (!files.length) return clean;
    const list = files.map((file) => `- ${file.path}`).join("\n");
    const ask = clean || STR[lang].lookFiles;
    return `${STR[lang].attachedIntro}\n${list}\n\n${ask}`;
  }

  function takeCloudKeys(data: {
    anthropic?: string;
    modeloAnthropic?: string;
    servidorUrl?: string;
    servidorClave?: string;
    servidorModelo?: string;
    servidorTipo?: string;
    servidorNombre?: string;
  }) {
    if (typeof data.anthropic === "string") {
      anthropicRef.current = data.anthropic;
      setAnthropicKey(data.anthropic);
    }
    if (data.modeloAnthropic) {
      anthropicModelRef.current = data.modeloAnthropic;
      setAnthropicModel(data.modeloAnthropic);
    }
    if (typeof data.servidorUrl === "string") {
      serverUrlRef.current = data.servidorUrl;
      setServerUrl(data.servidorUrl);
    }
    if (typeof data.servidorClave === "string") {
      serverKeyRef.current = data.servidorClave;
      setServerKey(data.servidorClave);
    }
    if (typeof data.servidorModelo === "string") {
      serverModelRef.current = data.servidorModelo;
      setServerModel(data.servidorModelo);
    }
    if (data.servidorTipo) {
      serverKindRef.current = data.servidorTipo;
      setServerKind(data.servidorTipo);
    }
    if (typeof data.servidorNombre === "string") {
      serverNameRef.current = data.servidorNombre;
      setServerName(data.servidorNombre);
    }
  }

  async function detectServerModels() {
    if (serverBusy) return;
    if (!serverUrlRef.current.trim()) {
      setServerMsgError(true);
      setServerMsg(t.intelNeedServer);
      return;
    }
    setServerBusy(true);
    setServerMsgError(false);
    setServerMsg(t.serverDetecting);
    try {
      const response = await fetch("/api/servidor/modelos", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          servidorUrl: serverUrlRef.current,
          servidorClave: serverKeyRef.current,
          servidorTipo: serverKindRef.current,
        }),
      });
      const data = (await response.json().catch(() => ({}))) as { detail?: string; modelos?: unknown };
      if (!response.ok) throw new Error(String(data.detail || t.intelCheckFail));
      const list = Array.isArray(data.modelos) ? data.modelos.filter((item): item is string => typeof item === "string" && Boolean(item)) : [];
      setServerModels(list);
      setServerMsg(fill(t.serverFound, { n: String(list.length) }));
      if (list.length && !list.includes(serverModelRef.current)) {
        setServerModel(list[0]);
        saveKeys({ servidorModelo: list[0] });
      }
    } catch (exc) {
      setServerMsgError(true);
      setServerMsg(exc instanceof Error ? exc.message : t.intelCheckFail);
    } finally {
      setServerBusy(false);
    }
  }

  function saveKeys(next: {
    gemini?: string;
    openai?: string;
    activa?: IntelProvider;
    modeloGemini?: string;
    modeloOpenai?: string;
    voz?: string;
    genero?: "mujer" | "hombre";
    vozGemini?: string;
    vozOpenai?: string;
    oido?: string;
    modeloLlamada?: string;
    modeloLlamadaOpenai?: string;
    anthropic?: string;
    modeloAnthropic?: string;
    servidorUrl?: string;
    servidorClave?: string;
    servidorModelo?: string;
    servidorTipo?: string;
    servidorNombre?: string;
  }) {
    if (next.anthropic !== undefined) anthropicRef.current = next.anthropic;
    if (next.modeloAnthropic !== undefined) anthropicModelRef.current = next.modeloAnthropic;
    if (next.servidorUrl !== undefined) serverUrlRef.current = next.servidorUrl;
    if (next.servidorClave !== undefined) serverKeyRef.current = next.servidorClave;
    if (next.servidorModelo !== undefined) serverModelRef.current = next.servidorModelo;
    if (next.servidorTipo !== undefined) serverKindRef.current = next.servidorTipo;
    if (next.servidorNombre !== undefined) serverNameRef.current = next.servidorNombre;
    if (next.modeloLlamada !== undefined) callModelRef.current = next.modeloLlamada;
    if (next.modeloLlamadaOpenai !== undefined) openaiCallModelRef.current = next.modeloLlamadaOpenai;
    if (next.gemini !== undefined) geminiRef.current = next.gemini;
    if (next.openai !== undefined) openaiRef.current = next.openai;
    if (next.activa !== undefined) providerRef.current = next.activa;
    if (next.modeloGemini !== undefined) geminiModelRef.current = next.modeloGemini;
    if (next.modeloOpenai !== undefined) openaiModelRef.current = next.modeloOpenai;
    if (next.voz !== undefined) voiceRef.current = next.voz;
    if (next.genero !== undefined) genderRef.current = next.genero;
    if (next.vozGemini !== undefined) voiceGeminiRef.current = next.vozGemini;
    if (next.vozOpenai !== undefined) voiceOpenaiRef.current = next.vozOpenai;
    if (next.oido !== undefined) hearingRef.current = next.oido;
    const body = {
      gemini: geminiRef.current,
      openai: openaiRef.current,
      activa: providerRef.current,
      modeloGemini: geminiModelRef.current,
      modeloOpenai: openaiModelRef.current,
      voz: voiceRef.current,
      genero: genderRef.current,
      vozGemini: voiceGeminiRef.current,
      vozOpenai: voiceOpenaiRef.current,
      oido: hearingRef.current,
      modeloLlamada: callModelRef.current,
      modeloLlamadaOpenai: openaiCallModelRef.current,
      anthropic: anthropicRef.current,
      modeloAnthropic: anthropicModelRef.current,
      servidorUrl: serverUrlRef.current,
      servidorClave: serverKeyRef.current,
      servidorModelo: serverModelRef.current,
      servidorTipo: serverKindRef.current,
      servidorNombre: serverNameRef.current,
    };
    keySave.current = keySave.current
      .catch(() => undefined)
      .then(async () => {
        const response = await fetch("/api/claves", {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        });
        const data = (await response.json()) as {
          lista?: boolean;
          activa?: string;
          modeloGemini?: string;
          modeloOpenai?: string;
          voz?: string;
          genero?: string;
          vozGemini?: string;
          vozOpenai?: string;
          oido?: string;
          modeloLlamada?: string;
          modeloLlamadaOpenai?: string;
          modeloAnthropic?: string;
          servidorUrl?: string;
          servidorModelo?: string;
          servidorTipo?: string;
        };
        if (data.modeloAnthropic) {
          anthropicModelRef.current = data.modeloAnthropic;
          setAnthropicModel(data.modeloAnthropic);
        }
        if (typeof data.servidorModelo === "string") {
          serverModelRef.current = data.servidorModelo;
          setServerModel(data.servidorModelo);
        }
        if (data.servidorTipo) {
          serverKindRef.current = data.servidorTipo;
          setServerKind(data.servidorTipo);
        }
        if (data.modeloLlamada) {
          callModelRef.current = data.modeloLlamada;
          setCallModel(data.modeloLlamada);
        }
        if (data.modeloLlamadaOpenai) {
          openaiCallModelRef.current = data.modeloLlamadaOpenai;
          setOpenaiCallModel(data.modeloLlamadaOpenai);
        }
        if (data.activa) {
          const activa = asProvider(data.activa);
          providerRef.current = activa;
          setProvider(activa);
        }
        if (data.modeloGemini) {
          geminiModelRef.current = data.modeloGemini;
          setGeminiModel(data.modeloGemini);
        }
        if (data.modeloOpenai) {
          openaiModelRef.current = data.modeloOpenai;
          setOpenaiModel(data.modeloOpenai);
        }
        if (data.voz) {
          voiceRef.current = data.voz;
          setVoiceId(data.voz);
        }
        if (data.genero === "mujer" || data.genero === "hombre") {
          genderRef.current = data.genero;
          setGender(data.genero);
        }
        if (data.vozGemini) {
          voiceGeminiRef.current = data.vozGemini;
          setVoiceGemini(data.vozGemini);
        }
        if (data.vozOpenai) {
          voiceOpenaiRef.current = data.vozOpenai;
          setVoiceOpenai(data.vozOpenai);
        }
        if (data.oido) {
          hearingRef.current = data.oido;
          setHearing(data.oido);
        }
        setKeysReady(Boolean(data.lista));
      });
  }

  const suggestions = [
    { title: t.suggDeskTitle, text: t.suggDeskText },
    { title: t.suggNoteTitle, text: fill(t.suggNoteText, { name }) },
    { title: t.suggPcTitle, text: t.suggPcText },
  ];
  const sensText = { baja: t.sensLow, media: t.sensMed, alta: t.sensHigh };
  const tagline: Partial<Record<MascotId, string>> = { luna: t.tagLuna, dino: t.tagDino, panter: t.tagPanter, atlas: t.tagAtlas };
  const modelChoices = provider === "openai" ? openaiModels : provider === "anthropic" ? anthropicModels : geminiModels;
  const modelId = provider === "openai" ? openaiModel : provider === "anthropic" ? anthropicModel : provider === "servidor" ? serverModel : geminiModel;
  const modelName = modelChoices.find((item) => item.id === modelId)?.nombre || modelId;
  const badgeBrand = provider === "servidor" ? serverName.trim() || t.serverBrand : provider === "anthropic" ? t.anthropicBrand : undefined;
  const callModelsLocalized = callModels.map((item) => ({
    ...item,
    nombre: callModelLabel(lang, item.id, item.nombre),
  }));
  const callModelName = callModelsLocalized.find((item) => item.id === callModel)?.nombre || callModel;
  const policiesBody = useMemo(() => termsText(lang), [lang]);

  useEffect(() => {
    if (!settingsOpen || settingsTab !== "intelligence" || intelTab !== "local") return;
    let cancel = false;
    const pull = () => {
      void fetch("/api/local/modelo")
        .then((response) => response.json())
        .then((data: { modelos?: LocalModelRow[] }) => {
          if (cancel || !Array.isArray(data.modelos) || !data.modelos.length) return;
          setLocalModels(data.modelos.map((item) => ({
            id: String(item.id || ""),
            nombre: String(item.nombre || ""),
            bytes: Number(item.bytes || 0),
            recibidos: Number(item.recibidos || 0),
            instalado: Boolean(item.instalado),
            estado: String(item.estado || "idle"),
            porcentaje: Number(item.porcentaje || 0),
            detalle: String(item.detalle || ""),
            orden: String(item.orden || ""),
            elegido: Boolean(item.elegido),
            externo: Boolean(item.externo),
            origen: String(item.origen || ""),
          })));
        })
        .catch(() => undefined);
      void fetch("/api/local/voz")
        .then((response) => response.json())
        .then((data: Partial<EarState>) => {
          if (!cancel) setVoice(asEar(data));
        })
        .catch(() => undefined);
      void fetch("/api/local/oido")
        .then((response) => response.json())
        .then((data: Partial<EarState>) => {
          if (!cancel) setEar(asEar(data));
        })
        .catch(() => undefined);
    };
    pull();
    const timer = window.setInterval(pull, 500);
    return () => {
      cancel = true;
      window.clearInterval(timer);
    };
  }, [settingsOpen, settingsTab, intelTab]);

  useEffect(() => {
    if (provider !== "local") return;
    if (!engineIntroUsed.current) {
      engineIntroUsed.current = true;
      setEngineIntro("on");
    }
    let cancel = false;
    let timer = 0;
    let misses = 0;
    const pull = () => {
      void fetch("/api/local/motor")
        .then((response) => response.json())
        .then((data: { estado?: string; porcentaje?: number; detalle?: string; nombre?: string; pasos?: EngineStep[] }) => {
          if (cancel) return;
          misses = 0;
          const estado = String(data.estado || "apagado");
          setEngine({
            estado,
            porcentaje: Number(data.porcentaje || 0),
            detalle: String(data.detalle || ""),
            nombre: String(data.nombre || ""),
            pasos: Array.isArray(data.pasos) ? data.pasos : [],
          });
          timer = window.setTimeout(pull, estado === "listo" ? 4000 : 700);
        })
        .catch(() => {
          if (cancel) return;
          misses += 1;
          if (misses >= 6) {
            setEngine((prev) => ({ ...prev, estado: "error", detalle: "sin-respuesta" }));
          }
          timer = window.setTimeout(pull, 1500);
        });
    };
    pull();
    return () => {
      cancel = true;
      window.clearTimeout(timer);
    };
  }, [provider]);

  useEffect(() => {
    if (engineIntro === "on" && engine.estado === "listo") {
      const timer = window.setTimeout(() => setEngineIntro("done"), 900);
      return () => window.clearTimeout(timer);
    }
    if (engineIntro === "on" && (engine.estado === "error" || engine.estado === "apagado" || provider !== "local")) {
      setEngineIntro("off");
    }
    if (engineIntro === "done") {
      const timer = window.setTimeout(() => setEngineIntro("off"), 1600);
      return () => window.clearTimeout(timer);
    }
    return undefined;
  }, [engineIntro, engine.estado, provider]);

  useEffect(() => {
    const preparing =
      provider === "local" &&
      (engine.estado === "cargando" ||
        engine.estado === "descargando-motor" ||
        engine.estado === "instalando" ||
        engineIntro === "on");
    if (!preparing) setEngineBusyHidden(false);
  }, [provider, engine.estado, engineIntro]);

  function intelFailText(detail: string) {
    const known: Record<string, string> = {
      "falta-gemini": t.intelNeedGemini,
      "falta-openai": t.intelNeedOpenai,
      "falta-anthropic": t.intelNeedAnthropic,
      "falta-servidor": t.intelNeedServer,
      "falta-modelo": t.intelNeedModel,
      "modelo-descargando": t.intelModelBusy,
      "borrar-fail": t.localDeleteFail,
      "no-requisitos": t.localNoReq,
      "sin-elegido": t.localNeedPick,
      "modelo-incompleto": t.intelModelPartial,
      "modelo-invalido": t.intelModelBad,
      "clave-invalida": t.intelKeyBad,
      "sin-saldo": t.intelNoCredit,
      fail: t.intelCheckFail,
    };
    return known[detail] || detail || t.intelCheckFail;
  }

  async function checkLocalNeeds(): Promise<boolean> {
    try {
      const data = (await fetch("/api/local/listo").then((response) => response.json())) as LocalNeeds;
      if (data.texto && data.voz && data.oido) return true;
      setLocalNeeds(data);
    } catch {
      setIntelError(true);
      setIntelMsg(t.intelCheckFail);
    }
    return false;
  }

  async function activateIntel(value: IntelTab) {
    if (intelBusy) return;
    if (provider === value) return;
    if (value === "local") {
      setIntelMsg("");
      if (!(await checkLocalNeeds())) return;
    }
    if (value === "gemini" && !geminiRef.current.trim()) {
      setIntelError(true);
      setIntelMsg(t.intelNeedGemini);
      return;
    }
    if (value === "openai" && !openaiRef.current.trim()) {
      setIntelError(true);
      setIntelMsg(t.intelNeedOpenai);
      return;
    }
    if (value === "anthropic" && !anthropicRef.current.trim()) {
      setIntelError(true);
      setIntelMsg(t.intelNeedAnthropic);
      return;
    }
    if (value === "servidor" && !serverUrlRef.current.trim()) {
      setIntelError(true);
      setIntelMsg(t.intelNeedServer);
      return;
    }
    setIntelBusy(true);
    setIntelError(false);
    setIntelMsg(t.intelChecking);
    try {
      const response = await fetch(value === "local" ? "/api/local/activar" : "/api/claves/activar", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: value === "local" ? undefined : JSON.stringify({
          activa: value,
          gemini: geminiRef.current,
          openai: openaiRef.current,
          modeloOpenai: openaiModelRef.current,
          modeloLlamadaOpenai: openaiCallModelRef.current,
          anthropic: anthropicRef.current,
          modeloAnthropic: anthropicModelRef.current,
          servidorUrl: serverUrlRef.current,
          servidorClave: serverKeyRef.current,
          servidorModelo: serverModelRef.current,
          servidorTipo: serverKindRef.current,
          servidorNombre: serverNameRef.current,
        }),
      });
      const data = (await response.json().catch(() => ({}))) as { detail?: string; activa?: string; mascota?: string };
      if (!response.ok && value === "local" && ["falta-voz", "sin-elegido", "falta-modelo", "modelo-descargando"].includes(String(data.detail || ""))) {
        setIntelMsg("");
        await checkLocalNeeds();
        return;
      }
      if (!response.ok) throw new Error(intelFailText(String(data.detail || "")));
      const chosen = data.activa && data.activa !== "ninguna" ? asProvider(data.activa) : value;
      providerRef.current = chosen;
      setProvider(chosen);
      setKeysReady(true);
      setIntelError(false);
      setIntelMsg(chosen === "local" ? t.intelLocalReady : t.intelReady);
    } catch (exc) {
      setIntelError(true);
      setIntelMsg(exc instanceof Error ? exc.message : t.intelCheckFail);
    } finally {
      setIntelBusy(false);
    }
  }

  function takeLocalModels(data: { modelos?: LocalModelRow[] }) {
    if (!Array.isArray(data.modelos) || !data.modelos.length) return;
    setLocalModels(data.modelos.map((item) => ({
      id: String(item.id || ""),
      nombre: String(item.nombre || ""),
      bytes: Number(item.bytes || 0),
      recibidos: Number(item.recibidos || 0),
      instalado: Boolean(item.instalado),
      estado: String(item.estado || "idle"),
      porcentaje: Number(item.porcentaje || 0),
      detalle: String(item.detalle || ""),
      orden: String(item.orden || ""),
      elegido: Boolean(item.elegido),
      externo: Boolean(item.externo),
      origen: String(item.origen || ""),
    })));
  }

  async function checkLocalRequirements(id: string) {
    const response = await fetch("/api/local/requisitos", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id }),
    });
    const data = (await response.json()) as ReqCheck;
    if (!response.ok) return;
    setReqModal(data);
    setReqPassed((prev) => ({ ...prev, [id]: data.puede }));
  }

  async function chooseLocalModel(id: string) {
    const response = await fetch("/api/local/elegir", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id }),
    });
    const data = (await response.json().catch(() => ({}))) as { modelos?: LocalModelRow[]; detail?: string };
    if (!response.ok) {
      setIntelError(true);
      setIntelMsg(intelFailText(String(data.detail || "")));
      return;
    }
    setIntelError(false);
    setIntelMsg("");
    takeLocalModels(data);
  }

  async function pauseLocalModel(id: string) {
    const response = await fetch("/api/local/pausar", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id }),
    });
    takeLocalModels((await response.json()) as { modelos?: LocalModelRow[] });
  }

  async function cancelLocalModel(id: string) {
    const response = await fetch("/api/local/cancelar", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id }),
    });
    takeLocalModels((await response.json()) as { modelos?: LocalModelRow[] });
  }

  async function recommendBotito() {
    const response = await fetch("/api/local/botito", { method: "POST" });
    const data = (await response.json()) as BotAdvice;
    if (!response.ok) return;
    setRecommendedId(data.recomendado || "");
    setBotModal(data);
  }

  async function downloadLocalModel(id: string) {
    setLocalModels((rows) => rows.map((row) => row.id === id ? { ...row, estado: "descargando", porcentaje: 0, recibidos: 0, detalle: "" } : row));
    try {
      const response = await fetch("/api/local/descargar", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id }),
      });
      const data = (await response.json()) as { modelos?: LocalModelRow[]; detail?: string };
      if (!response.ok) {
        setReqPassed((prev) => ({ ...prev, [id]: false }));
        setLocalModels((rows) => rows.map((row) => row.id === id ? { ...row, estado: "idle", detalle: "" } : row));
        setIntelError(true);
        setIntelMsg(intelFailText(String(data.detail || "no-requisitos")));
        return;
      }
      takeLocalModels(data);
    } catch {
      setLocalModels((rows) => rows.map((row) => row.id === id ? { ...row, estado: "error", detalle: "fail" } : row));
    }
  }

  async function deleteLocalModel(id: string) {
    setIntelError(false);
    setIntelMsg("");
    try {
      const response = await fetch("/api/local/borrar", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id }),
      });
      const data = (await response.json().catch(() => ({}))) as { detail?: string; modelos?: LocalModelRow[]; activa?: string };
      if (!response.ok) throw new Error(intelFailText(String(data.detail || "borrar-fail")));
      takeLocalModels(data);
      if (data.activa === "ninguna") {
        providerRef.current = "ninguna";
        setProvider("ninguna");
      }
    } catch (exc) {
      setIntelError(true);
      setIntelMsg(exc instanceof Error ? exc.message : t.localDeleteFail);
    }
  }

  async function voiceAction(action: CatalogAction, id = "") {
    setVoiceMsg("");
    if (action === "descargar") setVoice((prev) => ({ ...prev, estado: "descargando", id: id || prev.id, porcentaje: 0, recibidos: 0 }));
    try {
      const response = await fetch(`/api/local/voz/${action}`, id
        ? { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ id }) }
        : { method: "POST" });
      const data = (await response.json().catch(() => ({}))) as Partial<EarState> & { detail?: string; activa?: string };
      if (data.activa === "ninguna") {
        providerRef.current = "ninguna";
        setProvider("ninguna");
      }
      if (!response.ok) {
        setVoiceMsg(data.detail === "no-requisitos" ? t.speakNoDisk : intelFailText(String(data.detail || "fail")));
        const fresh = await fetch("/api/local/voz").then((item) => item.json()).catch(() => null);
        if (fresh) setVoice(asEar(fresh as Partial<EarState>));
        return;
      }
      setVoice(asEar(data));
    } catch {
      setVoiceMsg(t.speakFail);
    }
  }

  async function earAction(action: CatalogAction, id = "") {
    setEarMsg("");
    if (action === "descargar") setEar((prev) => ({ ...prev, estado: "descargando", id: id || prev.id, porcentaje: 0, recibidos: 0 }));
    try {
      const response = await fetch(`/api/local/oido/${action}`, id
        ? { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ id }) }
        : { method: "POST" });
      const data = (await response.json().catch(() => ({}))) as Partial<EarState> & { detail?: string; activa?: string };
      if (data.activa === "ninguna") {
        providerRef.current = "ninguna";
        setProvider("ninguna");
      }
      if (!response.ok) {
        setEarMsg(data.detail === "no-requisitos" ? t.earNoDisk : intelFailText(String(data.detail || "fail")));
        const fresh = await fetch("/api/local/oido").then((item) => item.json()).catch(() => null);
        if (fresh) setEar(asEar(fresh as Partial<EarState>));
        return;
      }
      setEar(asEar(data));
    } catch {
      setEarMsg(t.earFail);
    }
  }

  const settingsTabs: { id: SettingsTab; label: string }[] = [
    { id: "general", label: t.settingsTabGeneral },
    { id: "assistant", label: t.settingsTabAssistant },
    { id: "intelligence", label: t.settingsTabIntelligence },
    { id: "notifications", label: t.settingsTabNotifications },
    { id: "tasks", label: t.settingsTabTasks },
    { id: "timer", label: t.settingsTabTimer },
    { id: "notes", label: t.settingsTabNotes },
    { id: "policies", label: t.settingsTabPolicies },
  ];

  function openSettingsTab(id: SettingsTab) {
    setSettingsTab(id);
    setSettingsMenuOpen(false);
    setNotificationsOpen(false);
    setHistoryOpen(false);
    setAboutOpen(false);
    setChatOpen(true);
    setSettingsOpen(true);
  }

  function openAboutFromMenu() {
    setSettingsMenuOpen(false);
    setSettingsOpen(false);
    setNotificationsOpen(false);
    setHistoryOpen(false);
    setChatOpen(true);
    setAboutOpen(true);
  }

  if (pcMismatch) {
    return (
      <PcMismatch
        lang={lang}
        onAccept={() => {
          setPcMismatch(false);
          setNeedsSetup(true);
          setPrefsReady(false);
        }}
      />
    );
  }

  const notifications: { id: string; kind: "update" | "update-ready"; title: string; body: string; onOpen: () => void }[] = [];
  const notifUnread = notifications.reduce((count, item) => count + (notifSeen[item.id] ? 0 : 1), 0);
  const dismissNotif = (id: string) => {
    setNotifDismissed((prev) => {
      const next = { ...prev, [id]: true };
      try {
        localStorage.setItem(NOTIF_DISMISSED_KEY, JSON.stringify(next));
      } catch {
        /* almacenamiento no disponible */
      }
      return next;
    });
  };

  const engineReadyNow = provider === "local" && engineIntro === "done";
  const engineFailed = provider === "local" && engine.estado === "error" && engineErrorShown !== engine.detalle;
  const engineBusy =
    provider === "local" &&
    !engineReadyNow &&
    !engineFailed &&
    !engineBusyHidden &&
    (engine.estado === "cargando" || engine.estado === "descargando-motor" || engine.estado === "instalando" || engineIntro === "on");
  const engineFailBody =
    engine.detalle === "tiempo"
      ? t.engineFailTimeout
      : engine.detalle === "sin-respuesta"
        ? t.engineFailNet
        : engine.detalle === "runtime"
          ? t.engineFailRuntime
          : engine.detalle === "motor"
            ? t.engineFailMotor
            : t.engineFail;
  const engineFailDetail = ["", "no-cargo", "se-cerro", "tiempo", "sin-respuesta", "runtime", "motor"].includes(engine.detalle)
    ? ""
    : engine.detalle;
  const engineModal =
    engineBusy || engineFailed || engineReadyNow ? (
      <div className="update-modal engine-modal" role="dialog" aria-modal="true" aria-live="polite">
        <div className="update-modal-card upd-modal-pro">
          <div className="upd-modal-glow" aria-hidden="true" />
          {engineReadyNow ? (
            <>
              <div className="engine-done" aria-hidden="true"><CheckIcon /></div>
              <h2>{t.engineReadyTitle}</h2>
              <p className="settings-note">{fill(t.engineReady, { name: engine.nombre || t.localProvider })}</p>
            </>
          ) : engineFailed ? (
            <>
              <h2>{t.engineFailTitle}</h2>
              <p className="settings-note error">{engineFailBody}</p>
              {engineFailDetail ? <p className="settings-note">{engineFailDetail}</p> : null}
              <button type="button" className="upd-btn primary" onClick={() => setEngineErrorShown(engine.detalle)}>
                {t.localClose}
              </button>
            </>
          ) : (
            <>
              <button type="button" className="engine-close" aria-label={t.localClose} onClick={() => setEngineBusyHidden(true)}>
                <CloseIcon />
              </button>
              <p className="engine-percent">{Math.max(0, Math.min(100, engine.porcentaje))}<small>%</small></p>
              <p className="engine-percent-label">{t.enginePercent}</p>
              <div className="model-progress" role="progressbar" aria-valuenow={engine.porcentaje} aria-valuemin={0} aria-valuemax={100}>
                <span style={{ width: `${Math.max(0, Math.min(100, engine.porcentaje))}%` }} />
              </div>
              <h2>{t.engineTitle}</h2>
              {engine.pasos.length ? (
                <ul className="engine-steps">
                  {engine.pasos.map((step) => (
                    <li key={step.id} data-state={step.estado}>
                      <span className="engine-step-mark" aria-hidden="true">
                        {step.estado === "listo" ? <CheckIcon /> : step.estado === "activo" ? <i /> : null}
                      </span>
                      <span>{engineStepLabel(step.id, t)}</span>
                      {step.estado === "activo" && step.porcentaje > 0 ? <b>{step.porcentaje}%</b> : null}
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="settings-note">
                  {engine.estado === "instalando"
                    ? t.engineInstalling
                    : engine.estado === "descargando-motor"
                    ? fill(t.engineDownloading, { percent: String(engine.porcentaje) })
                    : engine.detalle === "calentando"
                      ? t.engineWarming
                      : fill(t.engineLoading, { name: engine.nombre || t.localProvider })}
                </p>
              )}
              <p className="settings-note">{t.engineNote}</p>
            </>
          )}
        </div>
      </div>
    ) : null;

  if (needsSetup === null) {
    return <div className="app" data-chat="open" />;
  }

  if (needsSetup) {
    return (
      <Setup
        onDone={() => {
          setNeedsSetup(false);
          setPrefsReady(false);
          void fetch("/api/identidad")
            .then((response) => response.json())
            .then((data: { mascota?: string; microfono?: string; camara?: string; sensibilidad?: string; umbralActivacion?: string; idioma?: string; mudo?: string; isla?: string; animacionesIsla?: string; inicio?: string; alertaTareas?: string }) => {
              setMascot(asMascot(data.mascota));
              setDeviceId(!data.microfono || data.microfono === "default" ? "" : data.microfono);
              setCameraId(!data.camara || data.camara === "default" ? "" : data.camara);
              setSensitivity(asSensitivity(data.sensibilidad));
              setWakeThreshold(asWakeThreshold(data.umbralActivacion));
              setLang(asLang(data.idioma));
              setIslandOn(data.isla !== "no");
              setIslandContextAnimationsOn(data.animacionesIsla !== "no");
              setTasksAlertOn(data.alertaTareas !== "no");
              setStartupOn(data.inicio === "si");
              const muted = data.mudo === "si";
              micMutedRef.current = muted;
              setMicMuted(muted);
              setPrefsReady(true);
            })
            .catch(() => setPrefsReady(true));
          void fetch("/api/claves")
            .then((response) => response.json())
            .then((data: { gemini?: string; openai?: string; activa?: string; lista?: boolean; anthropic?: string; modeloAnthropic?: string; servidorUrl?: string; servidorClave?: string; servidorModelo?: string; servidorTipo?: string; servidorNombre?: string }) => {
              setGeminiKey(data.gemini || "");
              setOpenaiKey(data.openai || "");
              takeCloudKeys(data);
              const activa = asProvider(data.activa);
              setProvider(activa);
              if (activa !== "ninguna") setIntelTab(activa);
              setKeysReady(Boolean(data.lista));
            })
            .catch(() => undefined);
        }}
      />
    );
  }

  return (
    <div className="app" data-chat={chatOpen ? "open" : "closed"}>
      {engineModal}
      <div className="grain" aria-hidden="true">
        <svg>
          <filter id="grain">
            <feTurbulence type="fractalNoise" baseFrequency="0.85" numOctaves="4" stitchTiles="stitch" />
          </filter>
          <rect width="100%" height="100%" filter="url(#grain)" />
        </svg>
      </div>

      <section className="stage" data-mood={shownMood} data-ear={onCall ? "hearing" : "idle"}>
        <div className="glow" />
        <Dust />
        <header className="topbar">
          <div className="brand">
            <p className="eyebrow">{t.eyebrow}</p>
            <h1>{name}</h1>
          </div>
          <div className="top-actions">
            <div className="notif-wrap">
              <button
                className={`chip round${notificationsOpen ? " on" : ""}`}
                type="button"
                aria-label={t.notifications}
                title={t.notifications}
                aria-expanded={notificationsOpen}
                onClick={() => {
                  setNotificationsOpen((value) => {
                    const next = !value;
                    if (next) {
                      setChatOpen(true);
                      setSettingsOpen(false);
                      setSettingsMenuOpen(false);
                      setAboutOpen(false);
                      setHistoryOpen(false);
                      setNotifSeen((prev) => {
                        const copy = { ...prev };
                        for (const item of notifications) copy[item.id] = true;
                        return copy;
                      });
                    }
                    return next;
                  });
                }}
              >
                <BellIcon />
                {notifUnread > 0 ? <span className="notif-badge">{notifUnread > 9 ? "9+" : notifUnread}</span> : null}
              </button>
            </div>
            <button
              className={`chip round${settingsMenuOpen ? " on" : ""}`}
              type="button"
              aria-label={t.settings}
              title={t.settings}
              aria-expanded={settingsMenuOpen}
              onClick={() => {
                setPickError("");
                setNotificationsOpen(false);
                setHistoryOpen(false);
                setAboutOpen(false);
                setChatOpen(true);
                setSettingsMenuOpen((value) => !value);
              }}
              >
                <GearIcon />
              </button>
            {!chatOpen ? (
              <button className="chat-toggle" type="button" onClick={() => setChatOpen(true)}>
                <ChatIcon />
                {t.openChat}
                {unread > 0 ? <span className="badge">{unread}</span> : null}
              </button>
            ) : null}
          </div>
        </header>

        <div className="center">
          <Mascot
            pose={pose}
            kind={mascot}
            play={pose === "idle" ? play : "rest"}
            onPoke={touchMascot}
            label={t.pokeMascot}
            stage
            voice={voiceNow}
            speech={speechMouth}
          />
          {onCall ? null : (
            <div className="stage-controls">
              <button
                className={`chip round mic-toggle${micMuted ? " off" : ""}`}
                type="button"
                aria-pressed={micMuted}
                aria-label={micMuted ? t.micUnmute : t.micMute}
                title={micMuted ? t.micUnmute : t.micMute}
                onClick={() => muteRef.current()}
              >
                {micMuted ? <MicOffIcon /> : <MicIcon />}
              </button>
              <button
                className="chip round listen-now"
                type="button"
                aria-label={t.listenNow}
                title={t.listenNow}
                onClick={() => startCall()}
              >
                <PhoneIcon />
              </button>
            </div>
          )}
          {onCall || (micMuted && !busy && !talking && keysReady !== false) ? null : (
            <div className="status-pill" data-pose={pose}>
              <span className="live" />
              {liveStatus}
              {busy ? <em>{seconds}s</em> : null}
              {mic === "on" && !busy && !micMuted ? (
                <span className="mini-meter" aria-hidden="true">
                  {[0.25, 0.55, 1, 0.55, 0.25].map((weight, index) => (
                    <i key={index} style={{ transform: `scaleY(${0.18 + Math.min(1, level * 1.6) * weight})` }} />
                  ))}
                </span>
              ) : null}
            </div>
          )}
          <AnimatePresence>
            {onCall ? (
              <CallPanel
                voiceRef={voiceNow}
                who={callWho}
                working={mood === "working" ? detail || t.working : ""}
                labels={{
                  title: t.onCall,
                  yo: t.you,
                  ia: name,
                  idle: t.callIdle,
                  hangUp: t.hangUp,
                  micMute: t.micMute,
                  micUnmute: t.micUnmute,
                }}
                micMuted={micMuted}
                onMute={() => muteRef.current()}
                onHangUp={hangUp}
              />
            ) : talking ? (
              <motion.button
                type="button"
                className="hush-voice"
                initial={{ opacity: 0, y: 6, scale: 0.95 }}
                animate={{ opacity: 1, y: 0, scale: 1 }}
                exit={{ opacity: 0, y: 4, scale: 0.95 }}
                onClick={hush}
              >
                <Square />
                {t.stopVoice}
              </motion.button>
            ) : null}
          </AnimatePresence>
          {heard ? <p className="heard">{heard}</p> : null}
          <AnimatePresence>
            {!chatOpen && lastReply ? (
              <motion.button
                key={lastReply.id}
                type="button"
                className={`say-bubble ${lastReply.kind}`}
                initial={{ opacity: 0, y: 12 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: 8 }}
                onClick={() => setChatOpen(true)}
              >
                <span className="say-text">
                  <Rich text={looksLikeHtml(lastReply.text) ? htmlToText(lastReply.text) : lastReply.text} />
                </span>
                <span className="say-more">{t.seeChat}</span>
              </motion.button>
            ) : null}
          </AnimatePresence>
        </div>
        <footer className="credit">
          <p className="credit-site">
            {t.developed ? <span>{t.developed}</span> : null}
            <a href="https://dino.softwcloud.com/" target="_blank" rel="noopener noreferrer">
              dino.softwcloud.com
            </a>
            {t.developedAfter ? <span>{t.developedAfter}</span> : null}
          </p>
          <p className="credit-version">{fill(t.versionLabel, { version: appVersion })}</p>
        </footer>
      </section>

      <section className="panel" aria-hidden={!chatOpen} inert={!chatOpen}>
        <div className="panel-inner">
          <header className="panel-head">
            {settingsOpen || aboutOpen ? null : (
            <button
              className={`chip round history-toggle${historyOpen ? " on" : ""}`}
              type="button"
              aria-label={historyOpen ? t.hideHistory : t.showHistory}
              title={historyOpen ? t.hideHistory : t.showHistory}
              aria-expanded={historyOpen}
              onClick={() => {
                setNotificationsOpen(false);
                setSettingsMenuOpen(false);
                setHistoryOpen((open) => !open);
              }}
            >
              <HistoryIcon />
            </button>
            )}
            <div className="avatar" aria-hidden="true">
              <Face kind={mascot} />
            </div>
            <div className="panel-title">
              <h2>{settingsOpen ? (settingsTabs.find((tab) => tab.id === settingsTab)?.label ?? t.settings) : aboutOpen ? t.aboutTitle : name}</h2>
              {settingsOpen || aboutOpen ? null : (
                <p>
                  <span className={`presence${busy ? " busy" : ""}`} />
                  {busy ? status : chatLabel(lang, chatTitle) === t.newChat ? t.online : chatLabel(lang, chatTitle)}
                </p>
              )}
            </div>
            <button
              className="chip round"
              type="button"
              aria-label={settingsOpen ? t.closeSettings : t.hideChat}
              onClick={() => {
                if (settingsOpen || settingsMenuOpen) {
                  setSettingsOpen(false);
                  setSettingsMenuOpen(false);
                  return;
                }
                if (aboutOpen) {
                  setAboutOpen(false);
                  return;
                }
                setNotificationsOpen(false);
                setHistoryOpen(false);
                setSettingsMenuOpen(false);
                setChatOpen(false);
              }}
            >
              <CloseIcon />
            </button>
          </header>

          <div className="panel-body" data-history={historyOpen || notificationsOpen || settingsMenuOpen ? "open" : "closed"}>
            {historyOpen || notificationsOpen || settingsMenuOpen ? (
              <button
                type="button"
                className={`history-scrim${notificationsOpen || settingsMenuOpen ? " soft" : ""}`}
                aria-label={settingsMenuOpen ? t.closeSettings : notificationsOpen ? t.notificationsHide : t.hideHistory}
                onClick={() => {
                  setHistoryOpen(false);
                  setNotificationsOpen(false);
                  setSettingsMenuOpen(false);
                }}
              />
            ) : null}
            <nav className="history" aria-label={t.conversations} hidden={!historyOpen}>
              <button type="button" className="history-new" disabled={busy} onClick={() => { setHistoryOpen(false); startChat(); }}>
                {t.newChat}
              </button>
              <div className="history-list">
                {chats.length === 0 ? <p className="history-empty">{t.noChats}</p> : null}
                {chats.map((chat) => (
                  <button
                    key={chat.id}
                    type="button"
                    className={chat.id === chatId ? "on" : ""}
                    disabled={busy}
                    onClick={() => {
                      setHistoryOpen(false);
                      void openChat(chat.id);
                    }}
                  >
                    {chatLabel(lang, chat.titulo || "")}
                  </button>
                ))}
              </div>
            </nav>
            <aside className="notif-drawer" aria-label={t.notifications} hidden={!notificationsOpen}>
              <div className="notif-drawer-head">
                <strong>{t.notifications}</strong>
                <button type="button" className="notif-close" aria-label={t.notificationsHide} onClick={() => setNotificationsOpen(false)}>
                  <CloseIcon />
                </button>
              </div>
              {notifications.length === 0 ? (
                <p className="notif-empty">{t.notificationsEmpty}</p>
              ) : (
                <ul className="notif-list">
                  {notifications.map((item) => (
                    <li key={item.id} className="notif-row">
                      <button
                        type="button"
                        className="notif-item"
                        onClick={() => {
                          setNotificationsOpen(false);
                          item.onOpen();
                        }}
                      >
                        <span className="notif-item-icon" aria-hidden="true">
                          {item.kind === "update-ready" ? <CheckIcon /> : <DownloadIcon />}
                        </span>
                        <span className="notif-item-copy">
                          <strong>{item.title}</strong>
                          <em>{item.body}</em>
                          <span>{t.notificationsOpenUpdates}</span>
                        </span>
                      </button>
                      <button
                        type="button"
                        className="notif-dismiss"
                        aria-label={t.notificationsDismiss}
                        title={t.notificationsDismiss}
                        onClick={() => dismissNotif(item.id)}
                      >
                        <CloseIcon />
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </aside>
            <aside className="notif-drawer settings-drawer" aria-label={t.settings} hidden={!settingsMenuOpen}>
              <div className="notif-drawer-head">
                <strong>{t.settings}</strong>
                <button type="button" className="notif-close" aria-label={t.closeSettings} onClick={() => setSettingsMenuOpen(false)}>
                  <CloseIcon />
                </button>
              </div>
              <div className="settings-menu">
                <ul className="settings-menu-list">
                  {settingsTabs.map((tab) => (
                    <li key={tab.id}>
                      <button
                        type="button"
                        className={`settings-menu-item${settingsOpen && settingsTab === tab.id ? " on" : ""}`}
                        onClick={() => openSettingsTab(tab.id)}
                      >
                        <SettingsTabIcon id={tab.id} />
                        <span>{tab.label}</span>
                      </button>
                    </li>
                  ))}
                </ul>
                <div className="settings-menu-foot">
                  <button
                    type="button"
                    className={`settings-menu-item${aboutOpen ? " on" : ""}`}
                    onClick={openAboutFromMenu}
                  >
                    <InfoIcon />
                    <span>{t.aboutOpen}</span>
                  </button>
                </div>
              </div>
            </aside>
            <div className="panel-main">
        {settingsOpen ? (
            <div className="settings">
              {(() => {
                const isMac = osInfo?.id ? osInfo.id === "mac" : /Mac/i.test(navigator.platform || navigator.userAgent);
                const isLinux = osInfo?.id === "linux";
                const name = osInfo?.nombre || (isMac ? "macOS" : isLinux ? "Linux" : "Windows");
                const details = [osInfo?.version, osInfo?.compilacion ? fill(t.osBuild, { b: osInfo.compilacion }) : "", osInfo?.bits ? fill(t.osBits, { b: osInfo.bits }) : ""].filter(Boolean);
                return (
                  <div className="settings-id">
                    <div className="settings-id-glow" aria-hidden="true" />
                    <span className={`settings-id-logo ${isMac ? "mac" : isLinux ? "linux" : "win"}`} aria-hidden="true">
                      {isMac ? <AppleIcon /> : isLinux ? <LinuxIcon /> : <WindowsIcon />}
                    </span>
                    <div className="settings-id-body">
                      <div className="settings-id-line">
                        <strong>{name}</strong>
                        <span className="settings-id-version">{fill(t.versionLabel, { version: appVersion })}</span>
                      </div>
                      <p className="settings-id-meta">
                        {details.length ? <span>{details.join(" · ")}</span> : null}
                        <span className="settings-id-id" title={t.userIdNote}>
                          {userPcId ? `ID ${userPcId}` : t.userIdMissing}
                        </span>
                        {userPcId ? (
                          <button
                            type="button"
                            className={`settings-id-copy${idCopied ? " done" : ""}`}
                            aria-label={idCopied ? t.userIdCopied : t.userIdCopy}
                            title={idCopied ? t.userIdCopied : t.userIdCopy}
                            onClick={() => {
                              void navigator.clipboard?.writeText(userPcId).then(() => {
                                setIdCopied(true);
                                window.setTimeout(() => setIdCopied(false), 1600);
                              });
                            }}
                          >
                            {idCopied ? <CheckIcon /> : <CopyIcon />}
                          </button>
                        ) : null}
                      </p>
                    </div>
                  </div>
                );
              })()}
              <div className="settings-pane">
              {settingsTab === "general" ? (
                <>
              <div className="island-row">
                <div>
                  <p className="settings-section">{t.islandSection}</p>
                  <p className="settings-note">{islandOn ? t.islandOnNote : t.islandOffNote}</p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={islandOn}
                  aria-label={t.islandSection}
                  className={`island-switch${islandOn ? " on" : ""}`}
                  onClick={() => {
                    const next = !islandOn;
                    setIslandOn(next);
                    void fetch("/api/identidad", {
                      method: "PUT",
                      headers: { "Content-Type": "application/json" },
                      body: JSON.stringify({ isla: next ? "si" : "no" }),
                    });
                  }}
                >
                  <span />
                </button>
              </div>
              <div className="island-row">
                <div>
                  <p className="settings-section">{t.islandActivitySection}</p>
                  <p className="settings-note">
                    {islandContextAnimationsOn ? t.islandActivityOn : t.islandActivityOff}
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={islandContextAnimationsOn}
                  aria-label={t.islandActivitySection}
                  className={`island-switch${islandContextAnimationsOn ? " on" : ""}`}
                  onClick={() => {
                    const next = !islandContextAnimationsOn;
                    setIslandContextAnimationsOn(next);
                    void fetch("/api/identidad", {
                      method: "PUT",
                      headers: { "Content-Type": "application/json" },
                      body: JSON.stringify({ animacionesIsla: next ? "si" : "no" }),
                    });
                  }}
                >
                  <span />
                </button>
              </div>
              <div className="island-row">
                <div>
                  <p className="settings-section">{t.startupSection}</p>
                  <p className="settings-note">
                    {startupOn ? (islandOn ? t.startupOnIsland : t.startupOnWindow) : t.startupOff}
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={startupOn}
                  aria-label={t.startupSection}
                  className={`island-switch${startupOn ? " on" : ""}`}
                  onClick={() => {
                    const next = !startupOn;
                    setStartupOn(next);
                    void fetch("/api/identidad", {
                      method: "PUT",
                      headers: { "Content-Type": "application/json" },
                      body: JSON.stringify({ inicio: next ? "si" : "no" }),
                    });
                  }}
                >
                  <span />
                </button>
              </div>
              <p className="settings-section">{t.langSection}</p>
              <div className="segmented" role="radiogroup" aria-label={t.langSection}>
                {(["es", "en", "hi"] as Lang[]).map((value) => (
                  <button
                    key={value}
                    type="button"
                    role="radio"
                    aria-checked={lang === value}
                    className={lang === value ? "on" : ""}
                    onClick={() => {
                      setLang(value);
                      void fetch("/api/identidad", {
                        method: "PUT",
                        headers: { "Content-Type": "application/json" },
                        body: JSON.stringify({ idioma: value }),
                      });
                    }}
                  >
                    {value === "hi" ? t.langHi : value === "en" ? t.langEn : t.langEs}
                  </button>
                ))}
              </div>
                </>
              ) : null}

              {settingsTab === "assistant" ? (
                <>
              <p className="settings-section">{t.mascotSection}</p>
              <div className="picker-grid">
                {MASCOTS.map((item) => (
                    <button
                      key={item.id}
                      type="button"
                      className={`pick${item.id === mascot ? " current" : ""}`}
                      data-mascota={item.id}
                      disabled={!item.ready || busy}
                      onClick={() => {
                        if (!item.ready) return;
                        void pickMascot(item.id);
                      }}
                    >
                      <span className="pick-face-wrap">
                        <span className="pick-face">
                          {item.ready ? <Face kind={item.id} /> : <span className="pick-soon">?</span>}
                        </span>
                      </span>
                      <strong>{item.name}</strong>
                      <span>{item.id === mascot ? t.inUse : tagline[item.id]}</span>
                    </button>
                ))}
              </div>
              <p className="settings-note">{t.mascotNote}</p>
              {pickError ? <p className="settings-note error">{pickError}</p> : null}
              <div className="settings-divider" />
              <p className="settings-section">{t.voiceModel}</p>
              <div className="segmented two" role="radiogroup" aria-label={t.voiceModel}>
                {(["mujer", "hombre"] as const).map((value) => (
                  <button
                    key={value}
                    type="button"
                    role="radio"
                    aria-checked={gender === value}
                    className={gender === value ? "on" : ""}
                    onClick={() => {
                      const fits = (kind: "gemini" | "openai", current: string) => {
                        const list = (kind === "openai" ? openaiVoices : geminiVoices)
                          .filter((item) => item.genero === value || item.genero === "ambos");
                        return list.some((item) => item.id === current) ? current : voiceFallback(kind, value);
                      };
                      const nextGemini = fits("gemini", voiceGemini);
                      const nextOpenai = fits("openai", voiceOpenai);
                      setGender(value);
                      setVoiceGemini(nextGemini);
                      setVoiceOpenai(nextOpenai);
                      saveKeys({ genero: value, vozGemini: nextGemini, vozOpenai: nextOpenai });
                    }}
                  >
                    {value === "hombre" ? t.voiceMan : t.voiceWoman}
                  </button>
                ))}
              </div>
              <PrettySelect
                id="voice-tone"
                label={t.voiceTone}
                value={provider === "openai" ? voiceOpenai : voiceGemini}
                options={(provider === "openai" ? openaiVoices : geminiVoices)
                  .filter((item) => item.genero === gender || item.genero === "ambos")
                  .map((item) => ({
                    id: item.id,
                    nombre: `${item.id.charAt(0).toUpperCase()}${item.id.slice(1)} · ${toneLabel(lang, item.tono)}`,
                  }))}
                onChange={(next) => {
                  if (provider === "openai") {
                    setVoiceOpenai(next);
                    saveKeys({ vozOpenai: next, genero: gender });
                  } else {
                    setVoiceGemini(next);
                    saveKeys({ vozGemini: next, genero: gender });
                  }
                }}
              />
              <p className="settings-note">{t.voiceNote}</p>
              <p className="settings-note">{provider === "openai" ? t.voiceHintOpenai : t.voiceHintGemini}</p>
              <div className="settings-divider" />
              <p className="settings-section">{t.micSection}</p>
              <PrettySelect
                id="mic-device"
                label={t.audioIn}
                value={deviceId}
                options={[
                  { id: "", nombre: t.defaultMic },
                  ...devices.map((item) => ({ id: item.deviceId, nombre: item.label })),
                ]}
                onChange={(next) => {
                  const label = devices.find((item) => item.deviceId === next)?.label ?? t.defaultMic;
                  setDeviceId(next);
                  void fetch("/api/identidad", {
                    method: "PUT",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify({
                      microfono: next || "default",
                      microfonoNombre: label,
                      sinMicrofono: "no",
                    }),
                  });
                }}
              />
              {mic === "on" ? (
                <div className="meter" aria-hidden="true">
                  <span style={{ width: `${Math.round(Math.min(1, level) * 100)}%` }} />
                </div>
              ) : null}
              <div className="settings-row">
                <button
                  className="test-mic"
                  type="button"
                  disabled={mic !== "on" || testing}
                  onClick={() => void controlsRef.current.test()}
                >
                  {testing ? t.testing : t.testMic}
                </button>
                {mic === "denied" ? (
                  <button className="chip" type="button" onClick={() => window.location.reload()}>
                    {t.retry}
                  </button>
                ) : null}
              </div>
              <p className="settings-label">{t.sensitivity}</p>
              <div className="segmented" role="radiogroup" aria-label={t.sensAria}>
                {(["baja", "media", "alta"] as Sensitivity[]).map((value) => (
                  <button
                    key={value}
                    type="button"
                    role="radio"
                    aria-checked={sensitivity === value}
                    className={sensitivity === value ? "on" : ""}
                    onClick={() => {
                      setSensitivity(value);
                      void fetch("/api/identidad", {
                        method: "PUT",
                        headers: { "Content-Type": "application/json" },
                        body: JSON.stringify({ sensibilidad: value }),
                      });
                    }}
                  >
                    {sensText[value]}
                  </button>
                ))}
              </div>
              {micError ? <p className="settings-note">{micError}</p> : null}
              <p className="settings-note">{fill(t.micNote, { name })}</p>
              <p className="settings-label">{t.wakeThreshold}</p>
              <div className="wake-threshold">
                <input
                  type="range"
                  min={0}
                  max={0.9}
                  step={0.05}
                  value={wakeThreshold}
                  aria-label={t.wakeThreshold}
                  onChange={(event) => {
                    const next = asWakeThreshold(event.target.value);
                    setWakeThreshold(next);
                    void fetch("/api/identidad", {
                      method: "PUT",
                      headers: { "Content-Type": "application/json" },
                      body: JSON.stringify({ umbralActivacion: next.toFixed(2) }),
                    });
                  }}
                />
                <strong>{wakeThreshold.toFixed(2)}</strong>
              </div>
              <p className="settings-note">{t.wakeThresholdNote}</p>
              <div className="settings-divider" />
              <p className="settings-section">{t.camSection}</p>
              <PrettySelect
                id="cam-device"
                label={t.camIn}
                value={cameraId}
                options={[
                  { id: "", nombre: t.defaultCam },
                  ...cameras.map((item) => ({ id: item.deviceId, nombre: item.label })),
                ]}
                onChange={(next) => {
                  const label = cameras.find((item) => item.deviceId === next)?.label ?? t.defaultCam;
                  setCameraId(next);
                  void fetch("/api/identidad", {
                    method: "PUT",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify({
                      camara: next || "default",
                      camaraNombre: label,
                      sinCamara: "no",
                    }),
                  });
                }}
              />
              <div className="cam-preview">
                <video ref={camVideoRef} muted playsInline autoPlay />
              </div>
              {camError ? (
                <div className="settings-row">
                  <p className="settings-note">{camError}</p>
                  <button className="chip" type="button" onClick={() => setCamTry((value) => value + 1)}>
                    {t.retry}
                  </button>
                </div>
              ) : (
                <p className="settings-note">{t.camNote}</p>
              )}
                </>
              ) : null}

              {settingsTab === "intelligence" ? (
                <>
              <p className="settings-section">{t.providerSection}</p>
              <div className="segmented five" role="tablist" aria-label={t.providerSection}>
                {([
                  ["gemini", "Gemini"],
                  ["openai", "ChatGPT"],
                  ["anthropic", t.anthropicBrand],
                  ["servidor", t.serverTab],
                  ["local", t.localProvider],
                ] as const).map(([value, label]) => (
                  <button
                    key={value}
                    type="button"
                    role="tab"
                    aria-selected={intelTab === value}
                    className={intelTab === value ? "on" : ""}
                    onClick={() => {
                      setIntelTab(value);
                      setIntelMsg("");
                      setIntelError(false);
                    }}
                  >
                    {label}
                  </button>
                ))}
              </div>
              {intelTab === "gemini" ? (
                <div className={`key-card gemini${provider === "gemini" ? " on" : ""}`}>
                  <label className="settings-label" htmlFor="gemini-key">{t.geminiKey}</label>
                  <div className="secret-row">
                    <input
                      id="gemini-key"
                      type={showGemini ? "text" : "password"}
                      value={geminiKey}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => {
                        geminiRef.current = event.target.value;
                        setGeminiKey(event.target.value);
                      }}
                      onBlur={(event) => saveKeys({ gemini: event.target.value })}
                    />
                    <button type="button" aria-label={showGemini ? t.hideKey : t.showKey} onClick={() => setShowGemini((value) => !value)}>
                      {showGemini ? <EyeOffIcon /> : <EyeIcon />}
                    </button>
                  </div>
                  <PrettySelect
                    id="gemini-model"
                    label={t.chatModel}
                    value={geminiModel}
                    options={geminiModels}
                    onChange={(next) => {
                      setGeminiModel(next);
                      saveKeys({ modeloGemini: next });
                    }}
                  />
                  <PrettySelect
                    id="call-model"
                    label={t.callModel}
                    value={callModel}
                    options={callModelsLocalized}
                    onChange={(next) => {
                      setCallModel(next);
                      saveKeys({ modeloLlamada: next });
                    }}
                  />
                  <p className="settings-note">{t.callNote}</p>
                </div>
              ) : null}
              {intelTab === "openai" ? (
                <div className={`key-card chatgpt${provider === "openai" ? " on" : ""}`}>
                  <label className="settings-label" htmlFor="openai-key">{t.openaiKey}</label>
                  <div className="secret-row">
                    <input
                      id="openai-key"
                      type={showOpenai ? "text" : "password"}
                      value={openaiKey}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => {
                        openaiRef.current = event.target.value;
                        setOpenaiKey(event.target.value);
                      }}
                      onBlur={(event) => saveKeys({ openai: event.target.value })}
                    />
                    <button type="button" aria-label={showOpenai ? t.hideKey : t.showKey} onClick={() => setShowOpenai((value) => !value)}>
                      {showOpenai ? <EyeOffIcon /> : <EyeIcon />}
                    </button>
                  </div>
                  <PrettySelect
                    id="openai-model"
                    label={t.chatModel}
                    value={openaiModel}
                    options={openaiModels}
                    onChange={(next) => {
                      setOpenaiModel(next);
                      saveKeys({ modeloOpenai: next });
                    }}
                  />
                  <PrettySelect
                    id="openai-call-model"
                    label={t.callModel}
                    value={openaiCallModel}
                    options={openaiCallModels}
                    onChange={(next) => {
                      setOpenaiCallModel(next);
                      saveKeys({ modeloLlamadaOpenai: next });
                    }}
                  />
                  <p className="settings-note">{t.callNote}</p>
                </div>
              ) : null}
              {intelTab === "anthropic" ? (
                <div className={`key-card claude${provider === "anthropic" ? " on" : ""}`}>
                  <label className="settings-label" htmlFor="anthropic-key">{t.anthropicKey}</label>
                  <div className="secret-row">
                    <input
                      id="anthropic-key"
                      type={showAnthropic ? "text" : "password"}
                      value={anthropicKey}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => {
                        anthropicRef.current = event.target.value;
                        setAnthropicKey(event.target.value);
                      }}
                      onBlur={(event) => saveKeys({ anthropic: event.target.value })}
                    />
                    <button type="button" aria-label={showAnthropic ? t.hideKey : t.showKey} onClick={() => setShowAnthropic((value) => !value)}>
                      {showAnthropic ? <EyeOffIcon /> : <EyeIcon />}
                    </button>
                  </div>
                  <PrettySelect
                    id="anthropic-model"
                    label={t.chatModel}
                    value={anthropicModel}
                    options={anthropicModels}
                    onChange={(next) => {
                      setAnthropicModel(next);
                      saveKeys({ modeloAnthropic: next });
                    }}
                  />
                </div>
              ) : null}
              {intelTab === "servidor" ? (
                <div className={`key-card servidor${provider === "servidor" ? " on" : ""}`}>
                  <p className="settings-note">{t.serverNote}</p>
                  <ServerFinder
                    lang={lang}
                    variant="settings"
                    currentUrl={serverUrl}
                    onUse={(found) => {
                      serverUrlRef.current = found.url;
                      setServerUrl(found.url);
                      setServerKind(found.tipo);
                      setServerModels(found.modelos);
                      const model = found.modelos.includes(serverModelRef.current) ? serverModelRef.current : found.modelos[0] || serverModelRef.current;
                      serverModelRef.current = model;
                      setServerModel(model);
                      const named = serverNameRef.current.trim() ? {} : { servidorNombre: found.nombre };
                      if (!serverNameRef.current.trim()) {
                        serverNameRef.current = found.nombre;
                        setServerName(found.nombre);
                      }
                      setServerMsgError(false);
                      setServerMsg(fill(t.serverFound, { n: String(found.modelos.length) }));
                      saveKeys({ servidorUrl: found.url, servidorTipo: found.tipo, servidorModelo: model, ...named });
                    }}
                  />
                  <label className="settings-label" htmlFor="server-url">{t.serverUrl}</label>
                  <div className="secret-row">
                    <input
                      id="server-url"
                      type="text"
                      value={serverUrl}
                      placeholder={t.serverUrlHint}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => {
                        serverUrlRef.current = event.target.value;
                        setServerUrl(event.target.value);
                        setServerModels([]);
                      }}
                      onBlur={(event) => saveKeys({ servidorUrl: event.target.value.trim() })}
                    />
                  </div>
                  <PrettySelect
                    id="server-kind"
                    label={t.serverKind}
                    value={serverKind}
                    options={serverKinds}
                    onChange={(next) => {
                      setServerKind(next);
                      setServerModels([]);
                      saveKeys({ servidorTipo: next });
                    }}
                  />
                  <label className="settings-label" htmlFor="server-key">{t.serverKey}</label>
                  <div className="secret-row">
                    <input
                      id="server-key"
                      type={showServerKey ? "text" : "password"}
                      value={serverKey}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => {
                        serverKeyRef.current = event.target.value;
                        setServerKey(event.target.value);
                      }}
                      onBlur={(event) => saveKeys({ servidorClave: event.target.value })}
                    />
                    <button type="button" aria-label={showServerKey ? t.hideKey : t.showKey} onClick={() => setShowServerKey((value) => !value)}>
                      {showServerKey ? <EyeOffIcon /> : <EyeIcon />}
                    </button>
                  </div>
                  {serverModels.length ? (
                    <PrettySelect
                      id="server-model"
                      label={t.serverModel}
                      value={serverModel}
                      options={(serverModels.includes(serverModel) || !serverModel ? serverModels : [serverModel, ...serverModels]).map((item) => ({ id: item, nombre: item }))}
                      onChange={(next) => {
                        setServerModel(next);
                        saveKeys({ servidorModelo: next });
                      }}
                    />
                  ) : (
                    <>
                      <label className="settings-label" htmlFor="server-model">{t.serverModel}</label>
                      <div className="secret-row">
                        <input
                          id="server-model"
                          type="text"
                          value={serverModel}
                          placeholder={t.serverModelHint}
                          autoComplete="off"
                          spellCheck={false}
                          onChange={(event) => {
                            serverModelRef.current = event.target.value;
                            setServerModel(event.target.value);
                          }}
                          onBlur={(event) => saveKeys({ servidorModelo: event.target.value.trim() })}
                        />
                      </div>
                    </>
                  )}
                  <button type="button" className="upd-btn ghost" disabled={serverBusy} onClick={() => void detectServerModels()}>
                    {serverBusy ? t.serverDetecting : t.serverDetect}
                  </button>
                  {serverMsg ? <p className={`settings-note${serverMsgError ? " error" : ""}`}>{serverMsg}</p> : null}
                  <label className="settings-label" htmlFor="server-name">{t.serverName}</label>
                  <div className="secret-row">
                    <input
                      id="server-name"
                      type="text"
                      value={serverName}
                      autoComplete="off"
                      spellCheck={false}
                      maxLength={60}
                      onChange={(event) => {
                        serverNameRef.current = event.target.value;
                        setServerName(event.target.value);
                      }}
                      onBlur={(event) => saveKeys({ servidorNombre: event.target.value.trim() })}
                    />
                  </div>
                </div>
              ) : null}
              {intelTab === "local" ? (
                <div className={`key-card local${provider === "local" ? " on" : ""}`}>
                  <p className="settings-note">{t.localNote}</p>
                  <button type="button" className="upd-btn ghost model-bot" onClick={() => void recommendBotito()}>
                    {t.localBot}
                  </button>
                  {localModels.length > 6 ? (
                    <PrettySelect
                      id="local-size"
                      label={t.catSize}
                      value={sizeFilter}
                      options={sizeOptions(lang).map((item) => ({ id: item.id, nombre: item.label }))}
                      onChange={(next) => setSizeFilter(next as SizeBucket)}
                    />
                  ) : null}
                  <div className="model-scroll">
                  <table className="model-table">
                    <thead>
                      <tr>
                        <th>{t.localColModel}</th>
                        <th>{t.localColSize}</th>
                        <th />
                      </tr>
                    </thead>
                    <tbody>
                      {localModels
                        .filter((row) => !sizeFilter || localModels.length <= 6 || row.elegido || row.estado === "descargando" || sizeBucket(row.bytes) === sizeFilter)
                        .map((row) => (
                        <Fragment key={row.id}>
                        <tr>
                          <td>
                            {row.instalado ? (
                              <label className="intel-check">
                                <input
                                  type="checkbox"
                                  checked={row.elegido}
                                  aria-label={row.nombre}
                                  onChange={() => {
                                    if (!row.elegido) void chooseLocalModel(row.id);
                                  }}
                                />
                                <strong>{row.nombre}</strong>
                              </label>
                            ) : (
                              <strong>{row.nombre}</strong>
                            )}
                            {recommendedId === row.id ? <span className="model-reco">{t.localRecommended}</span> : null}
                            {row.externo ? <p className="settings-note catalog-sub">{fill(t.localFromPc, { app: row.origen || "PC" })}</p> : null}
                            {row.detalle === "fail" ? <p className="settings-note error">{t.localFail}</p> : null}
                          </td>
                          <td className="model-size">{modelSize(row.bytes)}</td>
                          <td>
                            <div className="model-actions">
                              {row.estado === "descargando" ? (
                                <>
                                  <button type="button" className="upd-btn ghost" disabled={row.orden === "pausar" || row.orden === "cancelar"} onClick={() => void pauseLocalModel(row.id)}>
                                    {row.orden === "pausar" ? t.localPausing : t.localPause}
                                  </button>
                                  <button type="button" className="upd-btn danger" disabled={row.orden === "cancelar"} onClick={() => void cancelLocalModel(row.id)}>
                                    {row.orden === "cancelar" ? t.localCanceling : t.localCancel}
                                  </button>
                                </>
                              ) : row.estado === "pausado" ? (
                                <>
                                  <button type="button" className="upd-btn primary" onClick={() => void downloadLocalModel(row.id)}>
                                    {t.localResume}
                                  </button>
                                  <button type="button" className="upd-btn danger" onClick={() => void cancelLocalModel(row.id)}>
                                    {t.localCancel}
                                  </button>
                                </>
                              ) : row.externo ? null : row.instalado ? (
                                <button type="button" className="upd-btn danger" onClick={() => void deleteLocalModel(row.id)}>
                                  {t.localDelete}
                                </button>
                              ) : (
                                <>
                                  <button type="button" className="upd-btn primary" onClick={() => void checkLocalRequirements(row.id)}>
                                    {t.localCheck}
                                  </button>
                                  {reqPassed[row.id] ? (
                                    <button type="button" className="upd-btn ghost" onClick={() => void downloadLocalModel(row.id)}>
                                      {t.localDownload}
                                    </button>
                                  ) : null}
                                </>
                              )}
                            </div>
                          </td>
                        </tr>
                        {row.estado === "descargando" || row.estado === "pausado" ? (
                          <tr key={`${row.id}-progress`}>
                            <td colSpan={3}>
                              <p className="model-progress-label">
                                {row.estado === "pausado" ? `${t.localPaused} · ` : ""}
                                {fill(t.localProgress, {
                                  percent: String(row.porcentaje),
                                  done: modelSize(row.recibidos),
                                  total: modelSize(row.bytes),
                                })}
                              </p>
                              <div className="model-progress" role="progressbar" aria-valuenow={row.porcentaje} aria-valuemin={0} aria-valuemax={100}>
                                <span style={{ width: `${row.porcentaje}%` }} />
                              </div>
                            </td>
                          </tr>
                        ) : null}
                        </Fragment>
                      ))}
                    </tbody>
                  </table>
                  </div>
                  <div className="ear-card">
                    <div className="ear-head">
                      <strong>{t.speakTitle}</strong>
                      {voice.catalogo.length ? null : <span className="model-size">{modelSize(voice.bytes)}</span>}
                    </div>
                    <p className="settings-note">{voice.catalogo.length ? t.speakNoteCatalog : t.speakNote}</p>
                    {voice.catalogo.length ? (
                      <LocalCatalog
                        kind="voz"
                        variant="settings"
                        lang={lang}
                        piece={voice}
                        name={name}
                        act={(action, id) => voiceAction(action, id)}
                        select={({ id, label, value, options, onChange }) => (
                          <PrettySelect id={id} label={label} value={value} options={options.map((item) => ({ id: item.id, nombre: item.label }))} onChange={onChange} />
                        )}
                      />
                    ) : (
                    <div className="model-actions">
                      {voice.estado === "descargando" ? (
                        <button type="button" className="upd-btn danger" disabled={voice.orden === "cancelar"} onClick={() => void voiceAction("cancelar")}>
                          {voice.orden === "cancelar" ? t.localCanceling : t.localCancel}
                        </button>
                      ) : voice.instalado ? (
                        <>
                          <span className="ear-ready">{t.speakReady}</span>
                          <button type="button" className="upd-btn danger" onClick={() => void voiceAction("borrar")}>
                            {t.localDelete}
                          </button>
                        </>
                      ) : (
                        <button type="button" className="upd-btn primary" onClick={() => void voiceAction("descargar")}>
                          {t.localDownload}
                        </button>
                      )}
                    </div>
                    )}
                    {voice.estado === "descargando" && !voice.catalogo.length ? (
                      <>
                        <p className="model-progress-label">
                          {fill(t.localProgress, {
                            percent: String(voice.porcentaje),
                            done: modelSize(voice.recibidos),
                            total: modelSize(voice.bytes),
                          })}
                        </p>
                        <div className="model-progress" role="progressbar" aria-valuenow={voice.porcentaje} aria-valuemin={0} aria-valuemax={100}>
                          <span style={{ width: `${voice.porcentaje}%` }} />
                        </div>
                      </>
                    ) : null}
                    {voice.estado === "error" && !voice.catalogo.length ? <p className="settings-note error">{t.speakFail}</p> : null}
                    {voiceMsg ? <p className="settings-note error">{voiceMsg}</p> : null}
                  </div>
                  <div className="ear-card">
                    <div className="ear-head">
                      <strong>{t.earTitle}</strong>
                      {ear.catalogo.length ? null : <span className="model-size">{modelSize(ear.bytes)}</span>}
                    </div>
                    <p className="settings-note">{ear.catalogo.length ? t.earNoteCatalog : t.earNote}</p>
                    {ear.catalogo.length ? (
                      <LocalCatalog
                        kind="oido"
                        variant="settings"
                        lang={lang}
                        piece={ear}
                        name={name}
                        act={(action, id) => earAction(action, id)}
                        select={({ id, label, value, options, onChange }) => (
                          <PrettySelect id={id} label={label} value={value} options={options.map((item) => ({ id: item.id, nombre: item.label }))} onChange={onChange} />
                        )}
                      />
                    ) : (
                    <div className="model-actions">
                      {ear.estado === "descargando" ? (
                        <button type="button" className="upd-btn danger" disabled={ear.orden === "cancelar"} onClick={() => void earAction("cancelar")}>
                          {ear.orden === "cancelar" ? t.localCanceling : t.localCancel}
                        </button>
                      ) : ear.instalado ? (
                        <>
                          <span className="ear-ready">{t.earReady}</span>
                          <button type="button" className="upd-btn danger" onClick={() => void earAction("borrar")}>
                            {t.localDelete}
                          </button>
                        </>
                      ) : (
                        <button type="button" className="upd-btn primary" onClick={() => void earAction("descargar")}>
                          {t.localDownload}
                        </button>
                      )}
                    </div>
                    )}
                    {ear.estado === "descargando" && !ear.catalogo.length ? (
                      <>
                        <p className="model-progress-label">
                          {fill(t.localProgress, {
                            percent: String(ear.porcentaje),
                            done: modelSize(ear.recibidos),
                            total: modelSize(ear.bytes),
                          })}
                        </p>
                        <div className="model-progress" role="progressbar" aria-valuenow={ear.porcentaje} aria-valuemin={0} aria-valuemax={100}>
                          <span style={{ width: `${ear.porcentaje}%` }} />
                        </div>
                      </>
                    ) : null}
                    {ear.estado === "error" && !ear.catalogo.length ? <p className="settings-note error">{t.earFail}</p> : null}
                    {earMsg ? <p className="settings-note error">{earMsg}</p> : null}
                  </div>
                </div>
              ) : null}
              {reqModal ? (
                <div className="update-modal" role="dialog" aria-modal="true" onClick={() => setReqModal(null)}>
                  <div className="update-modal-card" onClick={(event) => event.stopPropagation()}>
                    <h2>{reqModal.nombre}</h2>
                    <p>{reqModal.puede ? fill(t.localReqYes, { name: reqModal.nombre }) : fill(t.localReqNo, { name: reqModal.nombre })}</p>
                    <p className={`req-line${reqModal.ramOk ? " ok" : " bad"}`}>
                      {fill(t.localReqRam, { have: modelSize(reqModal.ramTotal), need: modelSize(reqModal.ramMin) })} {reqModal.ramOk ? t.localReqOk : t.localReqBad}
                    </p>
                    <p className={`req-line${reqModal.discoOk ? " ok" : " bad"}`}>
                      {fill(t.localReqDisk, { have: modelSize(reqModal.discoLibre), need: modelSize(reqModal.discoMin) })} {reqModal.discoOk ? t.localReqOk : t.localReqBad}
                    </p>
                    <button type="button" className="upd-btn primary" onClick={() => setReqModal(null)}>{t.localClose}</button>
                  </div>
                </div>
              ) : null}
              {localNeeds ? (
                <div className="update-modal" role="dialog" aria-modal="true" onClick={() => setLocalNeeds(null)}>
                  <div className="update-modal-card upd-modal-pro needs-card" onClick={(event) => event.stopPropagation()}>
                    <div className="upd-modal-glow" aria-hidden="true" />
                    <h2>{t.needsTitle}</h2>
                    <p className="settings-note">{t.needsNote}</p>
                    <ul className="needs-list">
                      {[
                        {
                          key: "texto",
                          ok: localNeeds.texto,
                          title: t.needsText,
                          text: localNeeds.texto
                            ? fill(t.needsTextOk, { name: localNeeds.textoNombre || t.localName })
                            : localNeeds.textoDescargando
                              ? t.needsBusy
                              : t.needsTextBad,
                        },
                        {
                          key: "voz",
                          ok: localNeeds.voz,
                          title: t.needsVoice,
                          text: localNeeds.voz ? t.needsVoiceOk : localNeeds.vozDescargando ? t.needsBusy : t.needsVoiceBad,
                        },
                        {
                          key: "oido",
                          ok: localNeeds.oido,
                          title: t.needsEar,
                          text: localNeeds.oido ? t.needsEarOk : localNeeds.oidoDescargando ? t.needsBusy : t.needsEarBad,
                        },
                      ].map((item) => (
                        <li key={item.key} className={`needs-item${item.ok ? " ok" : " bad"}`}>
                          <span className="needs-icon" aria-hidden="true">{item.ok ? <CheckIcon /> : "!"}</span>
                          <div className="needs-copy">
                            <strong>{item.title}</strong>
                            <p>{item.text}</p>
                          </div>
                          <span className="needs-pill">{item.ok ? t.needsOk : t.needsMissing}</span>
                        </li>
                      ))}
                    </ul>
                    <button type="button" className="upd-btn primary" onClick={() => setLocalNeeds(null)}>{t.needsClose}</button>
                  </div>
                </div>
              ) : null}
              {botModal ? (
                <div className="update-modal" role="dialog" aria-modal="true" onClick={() => setBotModal(null)}>
                  <div className="update-modal-card" onClick={(event) => event.stopPropagation()}>
                    <h2>{t.localBot}</h2>
                    <p>{botModal.puede ? fill(t.localBotYes, { name: botModal.nombre }) : t.localBotNo}</p>
                    <button type="button" className="upd-btn primary" onClick={() => setBotModal(null)}>{t.localClose}</button>
                  </div>
                </div>
              ) : null}
              {(() => {
                const intelOn = intelTab === "local" ? provider === "local" && ear.instalado && localModels.some((row) => row.elegido && row.instalado) : provider === intelTab;
                const intelName = intelTab === "openai"
                  ? "ChatGPT"
                  : intelTab === "anthropic"
                    ? t.anthropicBrand
                    : intelTab === "servidor"
                      ? serverName.trim() || t.serverTab
                      : intelTab === "local"
                        ? t.localProvider
                        : "Gemini";
                return (
                  <label className={`intel-pick${intelOn ? " on" : ""}${intelBusy ? " busy" : ""}`}>
                    <input
                      type="checkbox"
                      checked={intelOn}
                      disabled={intelBusy}
                      aria-label={`${t.intelChoose} ${intelName}`}
                      onChange={() => void activateIntel(intelTab)}
                    />
                    <span className="intel-pick-box" aria-hidden="true">
                      <svg viewBox="0 0 20 20">
                        <path d="M4.8 10.4 8.2 13.8 15.2 6.4" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" />
                      </svg>
                    </span>
                    <span className="intel-pick-text">
                      <strong>{intelName}</strong>
                      {intelBusy || !intelOn ? <span>{intelBusy ? t.intelChecking : t.intelChoose}</span> : null}
                    </span>
                    {intelOn ? <span className="intel-pick-badge">{t.inUse}</span> : null}
                  </label>
                );
              })()}
              {intelMsg ? <p className={`settings-note${intelError ? " error" : ""}`}>{intelMsg}</p> : null}
              {intelTab !== "local" ? <p className="settings-note">{t.keyNote}</p> : null}
                </>
              ) : null}

              {settingsTab === "notifications" ? (
                <>
                  <p className="settings-section">{t.settingsTabNotifications}</p>
                  <p className="settings-note">{t.notifSettingsNote}</p>
                  <div className="island-row">
                    <div>
                      <p className="settings-section">{t.tasksAlertSection}</p>
                      <p className="settings-note">{t.tasksAlertNote}</p>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={tasksAlertOn}
                      aria-label={t.tasksAlertSection}
                      className={`island-switch${tasksAlertOn ? " on" : ""}`}
                      onClick={() => {
                        const next = !tasksAlertOn;
                        setTasksAlertOn(next);
                        void fetch("/api/identidad", {
                          method: "PUT",
                          headers: { "Content-Type": "application/json" },
                          body: JSON.stringify({ alertaTareas: next ? "si" : "no" }),
                        });
                      }}
                    >
                      <span />
                    </button>
                  </div>
                </>
              ) : null}

              {settingsTab === "tasks" ? <TasksSettings lang={lang} /> : null}
              {settingsTab === "timer" ? <TimerSettings lang={lang} /> : null}
              {settingsTab === "notes" ? <NotesSettings lang={lang} /> : null}

              {settingsTab === "policies" ? (
                <>
                  <p className="settings-section">{t.policiesTitle}</p>
                  <p className="settings-note">{t.policiesNote}</p>
                  <div className="settings-policies">{policiesBody}</div>
                </>
              ) : null}
              </div>
            </div>
          ) : aboutOpen ? (
            <About lang={lang} />
          ) : (
          <>
          <div className="thread" ref={thread}>
            {items.length === 0 && (
              <div className="empty">
                <div className="empty-face" aria-hidden="true">
                  <Face kind={mascot} />
                </div>
                <h3>{fill(t.hello, { name })}</h3>
                <p>{t.helloBody}</p>
                <div className="suggestions">
                  {suggestions.map((item) => (
                    <button key={item.title} type="button" onClick={() => void send(item.text)}>
                      <strong>{item.title}</strong>
                      <span>{item.text}</span>
                    </button>
                  ))}
                </div>
              </div>
            )}

            <AnimatePresence initial={false}>
              {items.map((item) => (
                <motion.div
                  key={item.id}
                  className={`entry ${item.kind}`}
                  initial={{ opacity: 0, y: 12, scale: 0.98 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  transition={{ duration: 0.26, ease: [0.2, 0.8, 0.2, 1] }}
                >
                  {item.kind === "assistant" ? (
                    <div className="avatar small" aria-hidden="true">
                      <Face kind={mascot} />
                    </div>
                  ) : null}
                  {item.kind === "tool" ? (
                    <ToolCard tool={item.tool} lang={lang} />
                  ) : item.kind === "assistant" ? (
                    <div className="reply">
                      <div className="reply-tools">
                        <ReplyCopy text={item.text} html={looksLikeHtml(item.text)} lang={lang} />
                      </div>
                      {looksLikeHtml(item.text) ? (
                        <div
                          className="bubble assistant html"
                          dangerouslySetInnerHTML={{ __html: sanitizeChatHtml(item.text) }}
                        />
                      ) : (
                        <p className="bubble assistant">
                          <Rich text={item.text} />
                        </p>
                      )}
                    </div>
                  ) : (
                    <p className={`bubble ${item.kind}`}>
                      <Rich text={item.text} />
                    </p>
                  )}
                </motion.div>
              ))}
            </AnimatePresence>
            {busy && mood === "thinking" ? (
              <div className="entry assistant">
                <div className="avatar small" aria-hidden="true">
                  <Face kind={mascot} />
                </div>
                <p className="bubble assistant typing" aria-label={t.thinking}>
                  <i />
                  <i />
                  <i />
                </p>
              </div>
            ) : null}
          </div>

        <form
          className="composer"
          onSubmit={(event) => {
            event.preventDefault();
            if (canStop) {
              stop();
              return;
            }
            const message = outgoing(draft);
            if (!message) return;
            setFiles([]);
            setAttachNote("");
            void send(message);
          }}
        >
          <label className="sr" htmlFor="prompt">
            {fill(t.messageFor, { name })}
          </label>
          <div className="composer-box">
          <button className="attach" type="button" aria-label={t.attach} title={t.attach} disabled={busy} onClick={() => void attachFiles()}>
            <PlusIcon />
          </button>
          <input
            ref={fileInput}
            className="sr"
            type="file"
            multiple
            onChange={(event) => {
              const chosen = event.target.files;
              event.target.value = "";
              if (chosen?.length) void uploadFiles(chosen);
            }}
          />
          <div className="composer-main">
            {files.length > 0 ? (
              <div className="file-row">
                {files.map((file) => (
                  <span key={file.id} className="file-chip" title={file.path}>
                    <span>{file.name}</span>
                    <button
                      type="button"
                      aria-label={fill(t.removeFile, { name: file.name })}
                      onClick={() => setFiles((prev) => prev.filter((item) => item.id !== file.id))}
                    >
                      ×
                    </button>
                  </span>
                ))}
              </div>
            ) : null}
          <textarea
            id="prompt"
            ref={box}
            rows={1}
            placeholder={fill(t.prompt, { name })}
            value={draft}
            disabled={busy}
            onChange={(event) => {
              setDraft(event.target.value);
              event.target.style.height = "auto";
              event.target.style.height = `${Math.min(event.target.scrollHeight, 140)}px`;
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                const message = outgoing(draft);
                if (!message || canStop) return;
                setFiles([]);
                setAttachNote("");
                void send(message);
              }
            }}
          />
          </div>
          {canStop ? (
            <button className="send stop" type="button" onClick={stop} aria-label={t.stop}>
              <Square />
            </button>
          ) : (
            <button className="send" type="submit" disabled={!draft.trim() && files.length === 0} aria-label={t.send}>
              <Arrow />
            </button>
          )}
          </div>
          {attachNote ? <p className="hint attach-note">{attachNote}</p> : null}
          <div className="hint">
            <ModelBadge
              provider={onCall && (provider === "gemini" || provider === "openai") ? "gemini" : provider}
              brandName={badgeBrand}
              name={provider === "local" ? engine.nombre || t.localName : provider === "anthropic" || provider === "servidor" ? modelName : onCall ? (provider === "openai" ? (openaiCallModels.find((item) => item.id === openaiCallModel)?.nombre || openaiCallModel) : callModelName) : modelName}
            />
          </div>
        </form>
          </>
          )}
            </div>
          </div>
        </div>
      </section>
    </div>
  );
}

function ToolCard({ tool, lang }: { tool: ToolState; lang: Lang }) {
  const copy = STR[lang];
  const output = [tool.stdout, tool.stderr].filter(Boolean).join("\n\n");
  const [open, setOpen] = useState(output.length < 320);
  const tone = tool.running ? "running" : tool.exitCode === 0 ? "ok" : "failed";
  const label = tool.running
    ? copy.toolRunning
    : tool.exitCode === 0
      ? copy.toolDone
      : tool.exitCode === 130
        ? copy.toolStopped
        : fill(copy.toolCode, { code: String(tool.exitCode ?? 1) });

  return (
    <article className={`tool ${tone}`}>
      <header>
        <span className="dot" />
        <div>
          <strong>{tool.explanation || shellName()}</strong>
          <em>{label}</em>
        </div>
      </header>
      <pre>{tool.command}</pre>
      {output && (
        <>
          {output.length >= 320 && (
            <button type="button" className="linkish" onClick={() => setOpen((value) => !value)}>
              {open ? copy.hideOutput : copy.showOutput}
            </button>
          )}
          {open && (
            <div className="out">
              <Rich text={output} />
            </div>
          )}
        </>
      )}
    </article>
  );
}

function safeHttp(raw: string): string {
  try {
    const url = new URL(raw);
    if (url.protocol !== "http:" && url.protocol !== "https:") return "";
    return url.href;
  } catch {
    return "";
  }
}

const CHAT_TAGS = new Set([
  "p", "br", "h1", "h2", "h3", "h4", "strong", "b", "em", "i", "u", "s", "mark", "small",
  "ul", "ol", "li", "table", "thead", "tbody", "tfoot", "tr", "th", "td", "caption",
  "blockquote", "hr", "code", "pre", "a", "span", "div", "sup", "sub", "q",
]);
const DROP_TAGS = new Set(["script", "style", "iframe", "object", "embed", "link", "meta", "form", "svg", "math"]);

function looksLikeHtml(text: string) {
  const source = text.replace(/^\s*```(?:html)?\s*/i, "").replace(/\s*```\s*$/i, "");
  return /<\/?(p|h[1-4]|ul|ol|li|table|thead|tbody|tr|th|td|blockquote|strong|em|br|pre|code|a|div|hr|mark)\b/i.test(source);
}

function htmlToText(raw: string) {
  const doc = new DOMParser().parseFromString(raw, "text/html");
  return (doc.body.textContent || "").replace(/\s+/g, " ").trim();
}

function htmlToPlain(raw: string) {
  const marked = raw
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<\/(td|th)>/gi, "\t$&")
    .replace(/<\/(p|h[1-6]|li|tr|blockquote|pre|div|table|ul|ol)>/gi, "\n$&");
  const doc = new DOMParser().parseFromString(marked, "text/html");
  return (doc.body.textContent || "")
    .split("\n")
    .map((line) => line.replace(/[ \u00a0]+/g, " ").replace(/\t /g, "\t").trim())
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function ReplyCopy({ text, html, lang }: { text: string; html: boolean; lang: Lang }) {
  const [done, setDone] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = async () => {
    const markup = html ? sanitizeChatHtml(text) : "";
    const plain = html ? htmlToPlain(markup) : text;
    try {
      if (html && typeof ClipboardItem !== "undefined" && navigator.clipboard?.write) {
        await navigator.clipboard.write([
          new ClipboardItem({
            "text/html": new Blob([markup], { type: "text/html" }),
            "text/plain": new Blob([plain], { type: "text/plain" }),
          }),
        ]);
      } else {
        await navigator.clipboard.writeText(plain);
      }
    } catch {
      const area = document.createElement("textarea");
      area.value = plain;
      document.body.appendChild(area);
      area.select();
      document.execCommand("copy");
      area.remove();
    }
    setDone(true);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setDone(false), 1600);
  };
  return (
    <button type="button" className={`reply-copy${done ? " done" : ""}`} onClick={() => void copy()} title={STR[lang].copyReply}>
      {done ? <CheckIcon /> : <CopyIcon />}
      <span>{done ? STR[lang].copiedReply : STR[lang].copyReply}</span>
    </button>
  );
}

function CopyIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="8.5" y="8.5" width="11" height="11" rx="2.6" stroke="currentColor" strokeWidth="1.7" fill="none" />
      <path d="M15.5 8.5V6.6c0-1.2-.9-2.1-2.1-2.1H6.6c-1.2 0-2.1.9-2.1 2.1v6.8c0 1.2.9 2.1 2.1 2.1h1.9" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" fill="none" />
    </svg>
  );
}

function sanitizeChatHtml(raw: string) {
  const source = raw.replace(/^\s*```(?:html)?\s*/i, "").replace(/\s*```\s*$/i, "");
  const doc = new DOMParser().parseFromString(source, "text/html");
  const clean = (node: Node) => {
    for (const child of [...node.childNodes]) {
      if (child.nodeType === Node.TEXT_NODE) continue;
      if (child.nodeType !== Node.ELEMENT_NODE) {
        child.remove();
        continue;
      }
      const el = child as HTMLElement;
      const tag = el.tagName.toLowerCase();
      clean(el);
      if (DROP_TAGS.has(tag) || !CHAT_TAGS.has(tag)) {
        if (DROP_TAGS.has(tag)) {
          el.remove();
          continue;
        }
        const parent = el.parentNode;
        if (!parent) continue;
        while (el.firstChild) parent.insertBefore(el.firstChild, el);
        el.remove();
        continue;
      }
      for (const attr of [...el.attributes]) {
        const name = attr.name.toLowerCase();
        if (name.startsWith("on") || name === "style" || name === "src" || name === "srcdoc") {
          el.removeAttribute(attr.name);
          continue;
        }
        if (tag === "a" && name === "href") {
          const href = safeHttp(attr.value);
          if (href) el.setAttribute("href", href);
          else el.removeAttribute(attr.name);
          continue;
        }
        if ((tag === "td" || tag === "th") && (name === "colspan" || name === "rowspan")) {
          const span = Number(attr.value);
          if (Number.isInteger(span) && span >= 1 && span <= 8) el.setAttribute(name, String(span));
          else el.removeAttribute(attr.name);
          continue;
        }
        el.removeAttribute(attr.name);
      }
      if (tag === "a") {
        el.setAttribute("target", "_blank");
        el.setAttribute("rel", "noopener noreferrer");
      }
    }
  };
  clean(doc.body);
  tidyChatHtml(doc);
  return doc.body.innerHTML;
}

const BLOCK_TAGS = new Set(["p", "h3", "h4", "ul", "ol", "li", "table", "blockquote", "pre", "hr"]);

function unwrap(el: Element) {
  const parent = el.parentNode;
  if (!parent) return;
  while (el.firstChild) parent.insertBefore(el.firstChild, el);
  el.remove();
}

function tidyChatHtml(doc: Document) {
  const body = doc.body;
  for (const el of [...body.querySelectorAll("span, div, u, small")]) unwrap(el);
  for (const el of [...body.querySelectorAll("h1, h2")]) {
    const heading = doc.createElement("h3");
    while (el.firstChild) heading.appendChild(el.firstChild);
    el.replaceWith(heading);
  }
  for (const el of [...body.querySelectorAll("li > p, p p, h3 strong, h4 strong, th strong, h3 b, h4 b, th b, strong strong, b b")]) unwrap(el);
  for (const el of [...body.querySelectorAll("p > strong:only-child, p > b:only-child")]) {
    const p = el.parentElement;
    if (p && p.textContent?.trim() === el.textContent?.trim()) unwrap(el);
  }
  for (const el of [...body.querySelectorAll("br")]) {
    const prev = el.previousSibling;
    const next = el.nextSibling;
    const edge = !prev || !next || (prev instanceof Element && BLOCK_TAGS.has(prev.tagName.toLowerCase())) || (next instanceof Element && BLOCK_TAGS.has(next.tagName.toLowerCase()));
    const double = next instanceof Element && next.tagName === "BR";
    if (edge || double) el.remove();
  }
  let changed = true;
  while (changed) {
    changed = false;
    for (const el of [...body.querySelectorAll("p, h3, h4, li, strong, b, em, i, blockquote, ul, ol, code, mark, a")]) {
      if (!el.textContent?.trim() && !el.querySelector("br, hr, table")) {
        el.remove();
        changed = true;
      }
    }
  }
  let loose: Node[] = [];
  const flush = (before: Node | null) => {
    if (loose.some((node) => node.textContent?.trim())) {
      const p = doc.createElement("p");
      for (const node of loose) p.appendChild(node);
      body.insertBefore(p, before);
    } else {
      for (const node of loose) node.parentNode?.removeChild(node);
    }
    loose = [];
  };
  for (const node of [...body.childNodes]) {
    const block = node instanceof Element && BLOCK_TAGS.has(node.tagName.toLowerCase());
    if (block) flush(node);
    else loose.push(node);
  }
  flush(null);
}

function Rich({ text }: { text: string }) {
  const nodes: ReactNode[] = [];
  const pattern = /(\*\*[^*\n]+\*\*)|\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)|(https?:\/\/[^\s<>"')\]]+)/g;
  let last = 0;
  let key = 0;
  for (const match of text.matchAll(pattern)) {
    const index = match.index ?? 0;
    if (index > last) nodes.push(<span key={key}>{text.slice(last, index)}</span>);
    key += 1;
    if (match[1]) {
      nodes.push(<strong key={key}>{match[1].slice(2, -2)}</strong>);
      last = index + match[0].length;
    } else if (match[2] && match[3]) {
      const href = safeHttp(match[3]);
      nodes.push(
        href ? (
          <a key={key} href={href} target="_blank" rel="noopener noreferrer">{match[2]}</a>
        ) : (
          <span key={key}>{match[2]}</span>
        ),
      );
      last = index + match[0].length;
    } else {
      const raw = match[4] || "";
      let end = raw.length;
      while (end > 0 && /[.,;:!?)]/.test(raw[end - 1] || "")) end -= 1;
      const href = safeHttp(raw.slice(0, end));
      const label = href ? new URL(href).hostname.replace(/^www\./, "") : raw;
      nodes.push(
        href ? (
          <a key={key} href={href} target="_blank" rel="noopener noreferrer">{label}</a>
        ) : (
          <span key={key}>{raw}</span>
        ),
      );
      key += 1;
      if (href && end < raw.length) nodes.push(<span key={key}>{raw.slice(end)}</span>);
      last = index + match[0].length;
    }
    key += 1;
  }
  if (last < text.length) nodes.push(<span key={key}>{text.slice(last)}</span>);
  return nodes;
}

function EyeIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M2.5 12S6.2 6.5 12 6.5 21.5 12 21.5 12 17.8 17.5 12 17.5 2.5 12 2.5 12Z" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <circle cx="12" cy="12" r="2.6" fill="none" stroke="currentColor" strokeWidth="1.7" />
    </svg>
  );
}

function EyeOffIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 5.5 19 18.5M9.2 9.4A3.2 3.2 0 0 0 14.6 15M6.2 7.8C4.2 9.2 2.8 12 2.8 12S6.4 17.5 12 17.5c1.3 0 2.5-.3 3.5-.8M10 6.7c.6-.1 1.3-.2 2-.2 5.6 0 9.2 5.5 9.2 5.5a16 16 0 0 1-2.4 2.8" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    </svg>
  );
}

function Arrow() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M5 12h14M13 6l6 6-6 6" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function PlusIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 6.5v11M6.5 12h11" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" />
    </svg>
  );
}

function MicIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="9" y="3" width="6" height="11" rx="3" fill="none" stroke="currentColor" strokeWidth="1.8" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
    </svg>
  );
}

function MicOffIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="9" y="3" width="6" height="11" rx="3" fill="none" stroke="currentColor" strokeWidth="1.8" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M4 4l16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
    </svg>
  );
}

function PhoneIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M6.6 3.8 8.9 3.3c.6-.1 1.2.2 1.4.8l1.1 2.9c.2.5.1 1.1-.4 1.5L9.4 9.8a12 12 0 0 0 4.8 4.8l1.3-1.6c.4-.5 1-.6 1.5-.4l2.9 1.1c.6.2.9.8.8 1.4l-.5 2.3c-.1.6-.7 1.1-1.3 1.1C10.6 18.5 5.5 13.4 5.5 5.1c0-.6.5-1.2 1.1-1.3Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function HangUpIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M2.6 13.4c5.3-4.6 13.5-4.6 18.8 0 .6.5.7 1.4.2 2l-1.6 2c-.4.5-1.1.7-1.7.4l-2.7-1.2c-.5-.2-.8-.8-.7-1.4l.3-1.8a11.6 11.6 0 0 0-6.4 0l.3 1.8c.1.6-.2 1.2-.7 1.4l-2.7 1.2c-.6.3-1.3.1-1.7-.4l-1.6-2c-.5-.6-.4-1.5.2-2Z"
        fill="currentColor"
      />
    </svg>
  );
}

function SettingsTabIcon({ id }: { id: SettingsTab }) {
  if (id === "general") return <SlidersIcon />;
  if (id === "assistant") return <AssistantIcon />;
  if (id === "intelligence") return <BrainIcon />;
  if (id === "notifications") return <BellIcon />;
  if (id === "tasks") return <ChecklistIcon />;
  if (id === "timer") return <TimerIcon />;
  if (id === "notes") return <NotesIcon />;
  return <ShieldCheckIcon />;
}

function TimerIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="12" cy="13.5" r="7" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <path d="M12 13.5V9.8M10 3.5h4M18.2 6.6l1.3-1.3" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    </svg>
  );
}

function NotesIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M6.5 3.5h8l4 4v12a1.5 1.5 0 0 1-1.5 1.5h-10.5A1.5 1.5 0 0 1 5 19.5V5a1.5 1.5 0 0 1 1.5-1.5Z" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" />
      <path d="M14.5 3.7v3.8h3.8M8.5 12h7M8.5 15.5h5" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function ChecklistIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="4" y="3.5" width="16" height="17" rx="3" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <path d="m7.6 9 1.4 1.4 2.6-2.7M7.6 15l1.4 1.4 2.6-2.7M13.8 9.2h3M13.8 15.2h3" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function BrainIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M12 5.1c-.9 0-1.7.4-2.2 1A3.1 3.1 0 0 0 7 5a3.2 3.2 0 0 0-2.7 4.7A3.1 3.1 0 0 0 5.2 15a3.3 3.3 0 0 0 2.8 3.7c.5.7 1.3 1.2 2.2 1.2H12V5.1Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinejoin="round"
      />
      <path
        d="M12 5.1c.9 0 1.7.4 2.2 1A3.1 3.1 0 0 1 17 5a3.2 3.2 0 0 1 2.7 4.7A3.1 3.1 0 0 1 18.8 15a3.3 3.3 0 0 1-2.8 3.7c-.5.7-1.3 1.2-2.2 1.2H12V5.1Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinejoin="round"
      />
      <path d="M12 8.4v8.8M9.5 10.4c.7.5 1.5.8 2.5.8M14.5 12.6c-.7.4-1.5.7-2.5.7" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}

function SlidersIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 7h16M4 12h16M4 17h16" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" fill="none" />
      <circle cx="8" cy="7" r="2.1" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <circle cx="15" cy="12" r="2.1" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <circle cx="10" cy="17" r="2.1" fill="none" stroke="currentColor" strokeWidth="1.7" />
    </svg>
  );
}

function AssistantIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="12" cy="8" r="3.1" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <path d="M5.8 18.4c1.3-2.6 3.5-3.9 6.2-3.9s4.9 1.3 6.2 3.9" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    </svg>
  );
}

function GearIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M12 8.6a3.4 3.4 0 1 0 0 6.8 3.4 3.4 0 0 0 0-6.8Zm8 4.6v-2.4l-2.2-.5a6.2 6.2 0 0 0-.6-1.5l1.2-1.9-1.7-1.7-1.9 1.2a6.2 6.2 0 0 0-1.5-.6L12.8 3.6h-2.4l-.5 2.2a6.2 6.2 0 0 0-1.5.6L6.5 5.2 4.8 6.9 6 8.8a6.2 6.2 0 0 0-.6 1.5l-2.2.5v2.4l2.2.5c.1.5.3 1 .6 1.5l-1.2 1.9 1.7 1.7 1.9-1.2c.5.3 1 .5 1.5.6l.5 2.2h2.4l.5-2.2c.5-.1 1-.3 1.5-.6l1.9 1.2 1.7-1.7-1.2-1.9c.3-.5.5-1 .6-1.5l2.2-.5Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function InfoIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="12" cy="12" r="8.4" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <path d="M12 11v5.2" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" />
      <circle cx="12" cy="7.9" r="1.1" fill="currentColor" />
    </svg>
  );
}

function BellIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M12 4.2a5 5 0 0 0-5 5v2.2c0 .7-.2 1.4-.6 2L5.2 15.8c-.3.5 0 1.2.6 1.2h12.4c.6 0 .9-.7.6-1.2L17.6 13.4c-.4-.6-.6-1.3-.6-2V9.2a5 5 0 0 0-5-5Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinejoin="round"
      />
      <path d="M10 18.2a2 2 0 0 0 4 0" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    </svg>
  );
}

function WindowsIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M3.5 5.6 10.6 4.6v6.9H3.5ZM11.8 4.4l8.7-1.2v8.3h-8.7ZM3.5 12.6h7.1v6.9l-7.1-1ZM11.8 12.6h8.7v8.2l-8.7-1.2Z" fill="currentColor" />
    </svg>
  );
}

function LinuxIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M12 2.8c-2.2 0-3.6 1.8-3.6 4.3 0 1.3.3 2.2-.6 3.6-1 1.5-2.6 3.4-2.6 6 0 .8.2 1.5.5 2.1-.9.5-1.4 1.1-1.2 1.7.3.9 2 .8 3.4.6 1 .6 2.4.9 4.1.9s3.1-.3 4.1-.9c1.4.2 3.1.3 3.4-.6.2-.6-.3-1.2-1.2-1.7.3-.6.5-1.3.5-2.1 0-2.6-1.6-4.5-2.6-6-.9-1.4-.6-2.3-.6-3.6 0-2.5-1.4-4.3-3.6-4.3Z"
        fill="currentColor"
      />
      <circle cx="10.6" cy="7" r="0.9" fill="#1b1b1b" />
      <circle cx="13.4" cy="7" r="0.9" fill="#1b1b1b" />
      <path d="M10.5 9.1c.5.5 1 .7 1.5.7s1-.2 1.5-.7" fill="none" stroke="#f2b33d" strokeWidth="1.2" strokeLinecap="round" />
    </svg>
  );
}

function AppleIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M16.4 12.7c0-2.3 1.9-3.4 2-3.5-1.1-1.6-2.8-1.8-3.4-1.8-1.4-.2-2.8.8-3.5.8-.7 0-1.8-.8-3-.8-1.5 0-3 .9-3.8 2.3-1.6 2.8-.4 7 1.2 9.3.8 1.1 1.7 2.4 2.9 2.3 1.2 0 1.6-.7 3-.7s1.8.7 3 .7c1.3 0 2.1-1.1 2.8-2.3.9-1.3 1.3-2.6 1.3-2.6s-2.5-1-2.5-3.7Z"
        fill="currentColor"
      />
      <path d="M14.2 5.9c.6-.8 1.1-1.9 1-3-.9 0-2.1.6-2.7 1.4-.6.7-1.1 1.8-1 2.9 1 .1 2.1-.5 2.7-1.3Z" fill="currentColor" />
    </svg>
  );
}

function DownloadIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 4v10" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" fill="none" />
      <path d="m8.5 11.5 3.5 3.5 3.5-3.5" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" fill="none" />
      <path d="M6 18.5h12" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" fill="none" />
    </svg>
  );
}

function ShieldCheckIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 3.5 19 6.2v5.3c0 4.4-2.9 7.5-7 9-4.1-1.5-7-4.6-7-9V6.2L12 3.5Z" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" fill="none" />
      <path d="m9.2 12.1 2 2 4-4.2" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" fill="none" />
    </svg>
  );
}

function CheckIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="m6.5 12.2 3.4 3.3 7.6-7.8" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" fill="none" />
    </svg>
  );
}

function ChatIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M4 6.5A2.5 2.5 0 0 1 6.5 4h11A2.5 2.5 0 0 1 20 6.5v7a2.5 2.5 0 0 1-2.5 2.5H10l-4.5 4v-4h0A1.5 1.5 0 0 1 4 14.5z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
      <path d="M8.5 10h7" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
    </svg>
  );
}

function CloseIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M7 7l10 10M17 7L7 17" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" />
    </svg>
  );
}

export function Face({ kind }: { kind: MascotId }) {
  if (kind === "dino") return <DinoFace />;
  if (kind === "panter") return <PanterFace />;
  if (kind === "atlas") return <NovaFace />;
  return <MoonFace />;
}

function NovaFace() {
  return (
    <svg viewBox="0 0 40 40" aria-hidden="true">
      <defs>
        <radialGradient id="nv-core" cx="40%" cy="34%" r="70%">
          <stop offset="0" stopColor="#e6fbff" />
          <stop offset="0.35" stopColor="#8cc4ca" />
          <stop offset="1" stopColor="#0a2228" />
        </radialGradient>
        <radialGradient id="nv-glow" cx="50%" cy="50%" r="50%">
          <stop offset="0.5" stopColor="#5cb6c2" stopOpacity="0.4" />
          <stop offset="1" stopColor="#5cb6c2" stopOpacity="0" />
        </radialGradient>
      </defs>
      <circle cx="20" cy="20" r="19" fill="url(#nv-glow)" />
      <path d="M4.5 16 A16 12 -20 0 1 30 6.5" fill="none" stroke="#ff8a2a" strokeWidth="1.6" strokeLinecap="round" />
      <path d="M35.5 24 A16 12 -20 0 1 12 34" fill="none" stroke="#ff8a2a" strokeWidth="1.4" strokeLinecap="round" />
      <circle cx="20" cy="20" r="10.5" fill="url(#nv-core)" stroke="#c8f6ff" strokeWidth="0.9" strokeOpacity="0.8" />
      <circle cx="30" cy="6.5" r="1.3" fill="#ffb15a" />
      <circle cx="12" cy="34" r="1.2" fill="#ffb15a" />
    </svg>
  );
}

function PanterFace() {
  return (
    <svg viewBox="0 0 40 40" aria-hidden="true">
      <circle cx="9" cy="10" r="6" fill="#2b2631" stroke="#6a5d76" strokeWidth="1" />
      <circle cx="31" cy="10" r="6" fill="#2b2631" stroke="#6a5d76" strokeWidth="1" />
      <circle cx="9.6" cy="10.6" r="3.4" fill="#f2a0ae" />
      <circle cx="30.4" cy="10.6" r="3.4" fill="#f2a0ae" />
      <ellipse cx="20" cy="22" rx="15.5" ry="13.5" fill="#2b2631" stroke="#6a5d76" strokeWidth="1" />
      <ellipse cx="14" cy="20.7" rx="3.8" ry="4.2" fill="#2a1406" stroke="#f1dcc4" strokeWidth="0.5" strokeOpacity="0.6" />
      <ellipse cx="26" cy="20.7" rx="3.8" ry="4.2" fill="#2a1406" stroke="#f1dcc4" strokeWidth="0.5" strokeOpacity="0.6" />
      <ellipse cx="14" cy="22.4" rx="2.7" ry="1.9" fill="#c98422" />
      <ellipse cx="26" cy="22.4" rx="2.7" ry="1.9" fill="#c98422" />
      <circle cx="15.2" cy="19.4" r="1.4" fill="#fff" />
      <circle cx="27.2" cy="19.4" r="1.4" fill="#fff" />
      <path d="M18.6 25 h2.8 l-1.4 1.6z" fill="#f08a9c" />
      <path d="M17.4 27.6q1.3 1.3 2.6 0q1.3 1.3 2.6 0" fill="none" stroke="#e7b9c4" strokeWidth="0.9" strokeLinecap="round" />
      <ellipse cx="10" cy="26" rx="2.2" ry="1.2" fill="#ff8597" opacity="0.5" />
      <ellipse cx="30" cy="26" rx="2.2" ry="1.2" fill="#ff8597" opacity="0.5" />
    </svg>
  );
}

function DinoFace() {
  return (
    <svg viewBox="0 0 40 40" aria-hidden="true">
      <path d="M12.2 13 C11 6.4 15.4 3.4 17.6 12.2 Z" fill="#f6a54a" />
      <path d="M16.2 12.4 C15.4 3.6 20.6 1.2 23.4 12 Z" fill="#ffd27a" />
      <path d="M22 12 C25 3.2 30.2 6.2 28.4 13 Z" fill="#f6a54a" />
      <circle cx="27" cy="10" r="3.4" fill="#f6a54a" />
      <circle cx="32" cy="15" r="3" fill="#f6a54a" />
      <circle cx="34.5" cy="21" r="2.6" fill="#f6a54a" />
      <circle cx="20" cy="22" r="14.5" fill="#6fc08e" />
      <circle cx="18" cy="19.5" r="11" fill="#a6e3bb" />
      <ellipse cx="20" cy="31" rx="7" ry="4" fill="#fff1cf" />
      <ellipse cx="14.5" cy="20.5" rx="2.1" ry="2.6" fill="#2b1d14" />
      <ellipse cx="25.5" cy="20.5" rx="2.1" ry="2.6" fill="#2b1d14" />
      <circle cx="15.2" cy="19.6" r="0.8" fill="#fff" />
      <circle cx="26.2" cy="19.6" r="0.8" fill="#fff" />
      <path d="M17 25.4q3 2.6 6 0" fill="#c2453a" stroke="#7a3424" strokeWidth="1.2" strokeLinecap="round" />
      <ellipse cx="10.8" cy="24.8" rx="2.2" ry="1.3" fill="#ff9488" opacity="0.55" />
      <ellipse cx="29.2" cy="24.8" rx="2.2" ry="1.3" fill="#ff9488" opacity="0.55" />
    </svg>
  );
}

function MoonFace() {
  return (
    <svg viewBox="0 0 40 40" aria-hidden="true">
      <circle cx="20" cy="21" r="15" fill="#aab4d4" stroke="#8c98c4" strokeWidth="0.8" />
      <circle cx="18.5" cy="19" r="12" fill="#eef1fa" />
      <circle cx="28" cy="13" r="2.2" fill="#c2cae3" />
      <circle cx="9.5" cy="28" r="1.8" fill="#c2cae3" />
      <circle cx="27" cy="30" r="1.4" fill="#c2cae3" />
      <ellipse cx="14.5" cy="20" rx="2.3" ry="2.8" fill="#141b44" />
      <ellipse cx="25.5" cy="20" rx="2.3" ry="2.8" fill="#141b44" />
      <circle cx="15.3" cy="19" r="0.9" fill="#fff" />
      <circle cx="26.3" cy="19" r="0.9" fill="#fff" />
      <path d="M17.6 24.6q2.4 3 4.8 0z" fill="#4a2f57" />
      <ellipse cx="11" cy="24.5" rx="2.2" ry="1.3" fill="#ff9aae" opacity="0.6" />
      <ellipse cx="29" cy="24.5" rx="2.2" ry="1.3" fill="#ff9aae" opacity="0.6" />
      <path d="M24 3.5a5 5 0 1 0 4.5 7 4 4 0 1 1-4.5-7z" fill="#ffe29a" />
    </svg>
  );
}

function Square() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="7" y="7" width="10" height="10" rx="1.5" fill="currentColor" />
    </svg>
  );
}
