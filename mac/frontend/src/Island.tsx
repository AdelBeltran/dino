import { useEffect, useRef, useState, type PointerEvent } from "react";
import { Mascot, type Play, type Pose } from "./Mascot";
import { STR, asLang, fill } from "./i18n";
import { asMascot, type MascotId } from "./mascots";
import { setNovaLevel } from "./orbe/novaLevel";
import { describeTask, fetchTasks, nextParts, type Tarea } from "./tasks";
import { IslandNotes, type NotesSignal } from "./IslandNotes";
import { clock, liveTimer, meetingAction, snap, timerAction, type MeetingState, type Snapshot, type TimerState } from "./timer";

const TASKS_HEIGHT = 440;
const TASKS_IDLE_MS = 30_000;
const NOTES_IDLE_MS = 45_000;

type Info = {
  pose?: Pose;
  status?: string;
  note?: string;
  name?: string;
  mascota?: MascotId;
  idioma?: string;
  llamada?: boolean;
  alerta?: boolean;
  alertaTipo?: string;
  animaciones?: boolean;
  voz?: "" | "yo" | "ia";
  mudo?: boolean;
  boca?: number;
};

const POSES: Pose[] = ["idle", "sleepy", "alert", "transcribing", "thinking", "writing", "working", "talking"];
type CritterPlay = "stroll" | "bounce" | "dance" | "peek" | "knock";
type NovaPlay = "glide" | "scan" | "pulse" | "warp" | "nudge";
type IslandPlay = CritterPlay | NovaPlay;
type ContextPlay = "browser" | "copy";
type ActivePlay = IslandPlay | ContextPlay;
const ISLAND_PLAYS: CritterPlay[] = ["stroll", "bounce", "dance", "peek", "knock"];
const NOVA_PLAYS: NovaPlay[] = ["glide", "scan", "pulse", "warp", "nudge"];
const MASCOT_PLAY: Record<CritterPlay | ContextPlay, Play> = {
  stroll: "wander",
  bounce: "stretch",
  dance: "dance",
  peek: "look",
  knock: "knock",
  browser: "look",
  copy: "wander",
};
const NOVA_POSE: Record<NovaPlay | ContextPlay, Pose> = {
  glide: "idle",
  scan: "thinking",
  pulse: "alert",
  warp: "working",
  nudge: "talking",
  browser: "thinking",
  copy: "working",
};

function normalize(value: unknown): Info {
  if (!value || typeof value !== "object") return {};
  const data = value as Record<string, unknown>;
  const pose = POSES.includes(data.pose as Pose) ? (data.pose as Pose) : undefined;
  return {
    pose,
    status: typeof data.status === "string" ? data.status : undefined,
    note: typeof data.note === "string" ? data.note : undefined,
    name: typeof data.name === "string" ? data.name : undefined,
    mascota: data.mascota === undefined ? undefined : asMascot(data.mascota),
    idioma: typeof data.idioma === "string" ? data.idioma : undefined,
    llamada: data.llamada === true,
    alerta: data.alerta === true,
    alertaTipo: typeof data.alertaTipo === "string" ? data.alertaTipo : "",
    animaciones: data.animaciones !== false,
    voz: data.voz === "yo" || data.voz === "ia" ? data.voz : "",
    mudo: data.mudo === true,
    boca: typeof data.boca === "number" ? data.boca : undefined,
  };
}

export function Island() {
  const [info, setInfo] = useState<Info>({});
  const [idlePlay, setIdlePlay] = useState<IslandPlay | null>(null);
  const [contextPlay, setContextPlay] = useState<ContextPlay | null>(null);
  const contextTimer = useRef(0);
  const contextActive = useRef(false);

  useEffect(() => {
    window.__lunaIsla = (value) => setInfo(normalize(value));
    const pull = () => {
      void window.pywebview?.api?.ultimo?.().then((value) => setInfo(normalize(value)));
    };
    window.addEventListener("pywebviewready", pull);
    pull();
    return () => {
      window.removeEventListener("pywebviewready", pull);
      window.__lunaIsla = undefined;
    };
  }, []);

  const pill = useRef<HTMLDivElement>(null);
  const eq = useRef<HTMLSpanElement>(null);
  const grab = useRef<{ x: number; y: number; moving: boolean; busy: boolean } | null>(null);
  const dragged = useRef(false);
  const opened = useRef(false);

  const onGrab = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || (event.target as HTMLElement).closest(".isla-hang, .isla-mic, .isla-call, .isla-extra-btn, .isla-tasks-close, .isla-tasks-list, .isla-meeting-icon")) return;
    grab.current = { x: event.screenX, y: event.screenY, moving: false, busy: false };
    dragged.current = false;
    event.currentTarget.setPointerCapture(event.pointerId);
  };

  const onDrag = (event: PointerEvent<HTMLDivElement>) => {
    const held = grab.current;
    const api = window.pywebview?.api;
    if (!held || !api?.agarrar) return;
    if (!held.moving) {
      if (Math.hypot(event.screenX - held.x, event.screenY - held.y) < 8) return;
      held.moving = true;
      held.busy = true;
      dragged.current = true;
      event.currentTarget.dataset.drag = "on";
      void api.agarrar().finally(() => {
        held.busy = false;
      });
      return;
    }
    if (held.busy) return;
    held.busy = true;
    void api.arrastrar?.().finally(() => {
      held.busy = false;
    });
  };

  const onDrop = (event: PointerEvent<HTMLDivElement>) => {
    const held = grab.current;
    grab.current = null;
    delete event.currentTarget.dataset.drag;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    if (held?.moving) {
      void window.pywebview?.api?.soltar?.();
      return;
    }
    if ((event.target as HTMLElement).closest(".isla-hang, .isla-mic, .isla-call, .isla-extra-btn, .isla-meeting-icon")) return;
    if (tasksOpenRef.current || meetOpenRef.current || notesOpenRef.current) return;
    opened.current = true;
    void window.pywebview?.api?.abrir?.();
  };
  const [speaker, setSpeaker] = useState<"" | "yo" | "ia">("");

  useEffect(() => {
    window.__lunaNivel = (who, bars) => {
      setSpeaker(who === "yo" || who === "ia" ? who : "");
      setNovaLevel(who ? Math.min(1, Math.max(0, ...bars) * 1.2) : 0);
      const el = eq.current;
      if (!el) return;
      Array.from(el.children).forEach((child, index) => {
        (child as HTMLElement).style.transform = `scaleY(${0.14 + (bars[index] ?? 0) * 0.86})`;
      });
    };
    return () => {
      window.__lunaNivel = undefined;
    };
  }, []);

  useEffect(() => {
    let frame = 0;
    let last = "";
    const report = () => {
      const el = pill.current;
      const forma = window.pywebview?.api?.forma;
      if (!el || !forma) return;
      const box = el.getBoundingClientRect();
      const key = [box.left, box.top, box.width, box.height].map(Math.round).join(",");
      if (key === last) return;
      last = key;
      void forma(box.left, box.top, box.width, box.height, window.devicePixelRatio || 1);
    };
    const track = () => {
      frame = requestAnimationFrame(track);
      report();
    };
    frame = requestAnimationFrame(track);
    // requestAnimationFrame se pausa cuando la ventana de la isla no tiene foco.
    const poll = window.setInterval(report, 150);
    const watcher = new ResizeObserver(report);
    if (pill.current) watcher.observe(pill.current);
    pill.current?.addEventListener("transitionend", report);
    const el = pill.current;
    return () => {
      cancelAnimationFrame(frame);
      window.clearInterval(poll);
      watcher.disconnect();
      el?.removeEventListener("transitionend", report);
    };
  }, []);

  const kind = info.mascota ?? "dino";
  const atlas = kind === "atlas";

  useEffect(() => {
    document.documentElement.dataset.mascota = kind;
  }, [kind]);

  const pose = info.pose ?? "idle";
  const name = info.name || "Luna";
  const lang = asLang(info.idioma);
  const active = pose !== "idle" && pose !== "sleepy";
  const onCall = Boolean(info.llamada);
  const alerting = Boolean(info.alerta);
  const reminding = alerting && info.alertaTipo === "tarea";
  const line = reminding
    ? (info.status || "").replace(/^[^:]{1,20}:\s*/, "") || STR[lang].reminderAlert
    : alerting
    ? STR[lang].securityAlert
    : info.mudo
      ? STR[lang].micOff
      : active
        ? info.status || ""
        : pose === "sleepy"
          ? STR[lang].resting
          : fill(STR[lang].sayName, { name });
  const sessionActive = onCall || alerting;
  const animationsOn = info.animaciones !== false;
  useEffect(() => {
    if (typeof info.boca === "number") document.documentElement.style.setProperty("--boca", String(info.boca));
  }, [info.boca]);

  useEffect(() => {
    const blocked = onCall || active || pose === "sleepy" || !animationsOn;
    if (blocked) {
      contextActive.current = false;
      window.clearTimeout(contextTimer.current);
      setContextPlay(null);
    }

    window.__lunaActividad = (activity) => {
      if (blocked || activity !== "copy") return;
      window.clearTimeout(contextTimer.current);
      contextActive.current = true;
      setIdlePlay(null);
      setContextPlay(activity);
      contextTimer.current = window.setTimeout(() => {
        contextActive.current = false;
        setContextPlay(null);
      }, 9000);
    };

    return () => {
      window.__lunaActividad = undefined;
      window.clearTimeout(contextTimer.current);
    };
  }, [active, onCall, pose, animationsOn]);

  useEffect(() => {
    let timer = 0;
    let stopped = false;
    let last: IslandPlay | null = null;

    if (!animationsOn || onCall || active || pose === "sleepy") {
      setIdlePlay(null);
      return;
    }

    const schedule = (delay: number) => {
      timer = window.setTimeout(() => {
        if (stopped) return;
        if (contextActive.current) {
          schedule(120_000);
          return;
        }
        const choices = (atlas ? NOVA_PLAYS : ISLAND_PLAYS).filter((item) => item !== last);
        const next = choices[Math.floor(Math.random() * choices.length)];
        last = next;
        setIdlePlay(next);
        timer = window.setTimeout(() => {
          if (stopped) return;
          setIdlePlay(null);
          schedule(120_000);
        }, 7200);
      }, delay);
    };

    schedule(120_000);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      setIdlePlay(null);
    };
  }, [active, onCall, pose, atlas, animationsOn]);

  const activePlay: ActivePlay | null = contextPlay ?? idlePlay;
  const [drop, setDrop] = useState<DropState | null>(null);
  const dropRef = useRef<DropState | null>(null);
  dropRef.current = drop;
  const langRef = useRef(lang);
  langRef.current = lang;

  useEffect(() => {
    let leaveTimer = 0;
    let doneTimer = 0;
    const hasFiles = (event: DragEvent) => Array.from(event.dataTransfer?.types || []).includes("Files");
    const busy = () => {
      const phase = dropRef.current?.phase;
      return phase === "upload" || phase === "done" || phase === "fail";
    };

    const over = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
      window.clearTimeout(leaveTimer);
      if (!busy() && dropRef.current?.phase !== "over") setDrop({ phase: "over", progress: 0, name: "" });
    };

    const leave = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      window.clearTimeout(leaveTimer);
      leaveTimer = window.setTimeout(() => {
        if (dropRef.current?.phase === "over") setDrop(null);
      }, 160);
    };

    const upload = (file: File, onProgress: (sent: number) => void) =>
      new Promise<string>((resolve, reject) => {
        const body = new FormData();
        body.append("file", file, file.name);
        const request = new XMLHttpRequest();
        request.open("POST", "/api/adjuntar");
        request.responseType = "json";
        request.upload.onprogress = (event) => onProgress(event.loaded);
        request.onload = () => {
          const data = (request.response || {}) as { ruta?: string; detail?: string };
          if (request.status >= 200 && request.status < 300 && data.ruta) resolve(data.ruta);
          else reject(new Error(typeof data.detail === "string" ? data.detail : ""));
        };
        request.onerror = () => reject(new Error(""));
        request.send(body);
      });

    const dropped = async (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      window.clearTimeout(leaveTimer);
      if (busy()) return;
      const files = Array.from(event.dataTransfer?.files || []).slice(0, 10);
      if (!files.length) {
        setDrop(null);
        return;
      }
      const name = files.length > 1 ? `${files[0].name} +${files.length - 1}` : files[0].name;
      const total = files.reduce((sum, file) => sum + file.size, 0) || 1;
      const started = performance.now();
      setDrop({ phase: "upload", progress: 0, name });
      const rutas: string[] = [];
      let before = 0;
      let real = 0;
      const bump = (value: number) =>
        setDrop((prev) => (prev && prev.phase === "upload" ? { ...prev, progress: Math.max(prev.progress, Math.min(99, value)) } : prev));
      const ease = window.setInterval(() => {
        const eased = Math.round(100 * (1 - Math.exp(-(performance.now() - started) / 350)));
        bump(Math.min(real, eased));
      }, 50);
      try {
        for (const file of files) {
          const ruta = await upload(file, (sent) => {
            real = Math.round(((before + sent) / total) * 100);
          });
          real = Math.round(((before + file.size) / total) * 100);
          before += file.size;
          rutas.push(ruta);
        }
        const wait = 1100 - (performance.now() - started);
        if (wait > 0) await new Promise((resolve) => window.setTimeout(resolve, wait));
        window.clearInterval(ease);
        setDrop({ phase: "done", progress: 100, name });
        void window.pywebview?.api?.archivo?.(rutas);
        doneTimer = window.setTimeout(() => setDrop(null), 1600);
      } catch (error) {
        window.clearInterval(ease);
        const detail = error instanceof Error ? error.message : "";
        setDrop({ phase: "fail", progress: 0, name, note: detail || STR[langRef.current].islaDropFail });
        doneTimer = window.setTimeout(() => setDrop(null), 2800);
      }
    };

    window.addEventListener("dragenter", over);
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", dropped);
    return () => {
      window.clearTimeout(leaveTimer);
      window.clearTimeout(doneTimer);
      window.removeEventListener("dragenter", over);
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", dropped);
    };
  }, []);

  const [tasksOpen, setTasksOpen] = useState(false);
  const [tasksClosing, setTasksClosing] = useState(false);
  const [tasks, setTasks] = useState<Tarea[]>([]);
  const [highlight, setHighlight] = useState("");
  const [fresh, setFresh] = useState<string[]>([]);
  const tasksOpenRef = useRef(false);
  const lastTaskChange = useRef(0);
  const knownTasks = useRef<Map<string, string>>(new Map());
  const closeTimer = useRef(0);

  const closeTasks = useRef(() => {});
  closeTasks.current = () => {
    if (!tasksOpenRef.current) return;
    setTasksClosing(true);
    window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout(() => {
      tasksOpenRef.current = false;
      setTasksOpen(false);
      setTasksClosing(false);
      setHighlight("");
      setFresh([]);
      void window.pywebview?.api?.panel?.(0);
    }, 520);
  };

  const loadTasks = useRef<(first: boolean) => Promise<void>>(async () => {});
  loadTasks.current = async (first: boolean) => {
    try {
      const list = await fetchTasks();
      const next = new Map(list.map((task) => [task.id, JSON.stringify(task)]));
      const before = knownTasks.current;
      const changed = list.filter((task) => before.get(task.id) !== next.get(task.id)).map((task) => task.id);
      if (!first && (changed.length || before.size !== next.size)) {
        lastTaskChange.current = Date.now();
        setFresh(changed);
      }
      knownTasks.current = next;
      setTasks(list);
    } catch {
      /* el servidor todavía no responde */
    }
  };

  useEffect(() => {
    window.__lunaTareas = (signal) => {
      lastTaskChange.current = Date.now();
      setHighlight(signal?.resalta || "");
      void loadTasks.current(!tasksOpenRef.current);
      window.clearTimeout(closeTimer.current);
      setTasksClosing(false);
      if (tasksOpenRef.current) return;
      tasksOpenRef.current = true;
      setDrop(null);
      void Promise.resolve(window.pywebview?.api?.panel?.(TASKS_HEIGHT)).finally(() => {
        window.setTimeout(() => setTasksOpen(true), 40);
      });
    };
    return () => {
      window.__lunaTareas = undefined;
    };
  }, []);

  useEffect(() => {
    if (!tasksOpen) return;
    const poll = window.setInterval(() => void loadTasks.current(false), 1500);
    const idle = window.setInterval(() => {
      if (Date.now() - lastTaskChange.current > TASKS_IDLE_MS) closeTasks.current();
    }, 1000);
    return () => {
      window.clearInterval(poll);
      window.clearInterval(idle);
    };
  }, [tasksOpen]);

  const wasOnCall = useRef(onCall);
  useEffect(() => {
    if (wasOnCall.current && !onCall && tasksOpenRef.current) {
      const timer = window.setTimeout(() => closeTasks.current(), 3500);
      wasOnCall.current = onCall;
      return () => window.clearTimeout(timer);
    }
    wasOnCall.current = onCall;
    return undefined;
  }, [onCall]);

  const [timerShot, setTimerShot] = useState<Snapshot<TimerState | null>>(snap(null));
  const [meeting, setMeeting] = useState<MeetingState | null>(null);
  const [, setTick] = useState(0);

  useEffect(() => {
    let stopped = false;
    const pull = async () => {
      try {
        const response = await fetch("/api/isla-extra", { cache: "no-store" });
        if (!response.ok || stopped) return;
        const data = (await response.json()) as { temporizador?: TimerState | null; reunion?: MeetingState | null };
        setTimerShot(snap(data.temporizador || null));
        setMeeting(data.reunion || null);
      } catch {
        /* el servidor todavía no responde */
      }
    };
    void pull();
    const poll = window.setInterval(() => void pull(), 1000);
    return () => {
      stopped = true;
      window.clearInterval(poll);
    };
  }, []);

  const [writing, setWriting] = useState(false);
  const [meetOpen, setMeetOpen] = useState(false);
  const [meetClosing, setMeetClosing] = useState(false);
  const meetOpenRef = useRef(false);
  const meetTimer = useRef(0);
  const seenPoints = useRef(-1);
  const meetList = useRef<HTMLDivElement>(null);
  const meetPoints = meeting?.puntos ?? -1;

  useEffect(() => {
    const before = seenPoints.current;
    seenPoints.current = meetPoints;
    if (meetPoints < 0 || before < 0 || meetPoints <= before) return undefined;
    setWriting(true);
    const stop = window.setTimeout(() => setWriting(false), 4200);
    const list = meetList.current;
    if (list) window.setTimeout(() => list.scrollTo({ top: list.scrollHeight, behavior: "smooth" }), 60);
    return () => window.clearTimeout(stop);
  }, [meetPoints]);

  const openMeet = () => {
    window.clearTimeout(meetTimer.current);
    setMeetClosing(false);
    if (meetOpenRef.current) return;
    meetOpenRef.current = true;
    setDrop(null);
    void Promise.resolve(window.pywebview?.api?.panel?.(TASKS_HEIGHT)).finally(() => {
      window.setTimeout(() => {
        setMeetOpen(true);
        window.setTimeout(() => meetList.current?.scrollTo({ top: meetList.current.scrollHeight }), 80);
      }, 40);
    });
  };
  const closeMeet = useRef(() => {});
  closeMeet.current = () => {
    if (!meetOpenRef.current) return;
    setMeetClosing(true);
    window.clearTimeout(meetTimer.current);
    meetTimer.current = window.setTimeout(() => {
      meetOpenRef.current = false;
      setMeetOpen(false);
      setMeetClosing(false);
      if (!tasksOpenRef.current) void window.pywebview?.api?.panel?.(0);
    }, 520);
  };

  useEffect(() => {
    if (meeting || !meetOpenRef.current) return undefined;
    const timer = window.setTimeout(() => closeMeet.current(), 1500);
    return () => window.clearTimeout(timer);
  }, [meeting]);

  const [notesOpen, setNotesOpen] = useState(false);
  const [notesClosing, setNotesClosing] = useState(false);
  const [notesSignal, setNotesSignal] = useState<NotesSignal>({});
  const notesOpenRef = useRef(false);
  const notesTimer = useRef(0);
  const notesSeen = useRef(0);

  const closeNotes = useRef(() => {});
  closeNotes.current = () => {
    if (!notesOpenRef.current) return;
    setNotesClosing(true);
    window.clearTimeout(notesTimer.current);
    notesTimer.current = window.setTimeout(() => {
      notesOpenRef.current = false;
      setNotesOpen(false);
      setNotesClosing(false);
      if (!tasksOpenRef.current && !meetOpenRef.current) void window.pywebview?.api?.panel?.(0);
    }, 520);
  };

  useEffect(() => {
    window.__lunaNotas = (signal) => {
      notesSeen.current = Date.now();
      setNotesSignal({ ...signal, t: signal?.t || Date.now() });
      window.clearTimeout(notesTimer.current);
      setNotesClosing(false);
      if (notesOpenRef.current) return;
      notesOpenRef.current = true;
      setDrop(null);
      if (tasksOpenRef.current) {
        tasksOpenRef.current = false;
        setTasksOpen(false);
      }
      if (meetOpenRef.current) {
        meetOpenRef.current = false;
        setMeetOpen(false);
      }
      void Promise.resolve(window.pywebview?.api?.panel?.(TASKS_HEIGHT)).finally(() => {
        window.setTimeout(() => setNotesOpen(true), 40);
      });
    };
    window.__lunaNotasCerrar = () => closeNotes.current();
    return () => {
      window.__lunaNotas = undefined;
      window.__lunaNotasCerrar = undefined;
    };
  }, []);

  const notesWasOnCall = useRef(onCall);
  useEffect(() => {
    const ended = notesWasOnCall.current && !onCall;
    notesWasOnCall.current = onCall;
    if (!ended || !notesOpenRef.current) return undefined;
    const timer = window.setTimeout(() => closeNotes.current(), 3500);
    return () => window.clearTimeout(timer);
  }, [onCall]);

  useEffect(() => {
    if (!notesOpen) return undefined;
    const idle = window.setInterval(() => {
      if (Date.now() - notesSeen.current > NOTES_IDLE_MS) closeNotes.current();
    }, 1000);
    return () => window.clearInterval(idle);
  }, [notesOpen]);

  useEffect(() => {
    if (!tasksOpen) return;
    if (meetOpenRef.current) {
      window.clearTimeout(meetTimer.current);
      meetOpenRef.current = false;
      setMeetOpen(false);
      setMeetClosing(false);
    }
    if (notesOpenRef.current) {
      window.clearTimeout(notesTimer.current);
      notesOpenRef.current = false;
      setNotesOpen(false);
      setNotesClosing(false);
    }
  }, [tasksOpen]);

  useEffect(() => {
    if (!timerShot.value || timerShot.value.pausado) return;
    const tick = window.setInterval(() => setTick((value) => value + 1), 250);
    return () => window.clearInterval(tick);
  }, [timerShot]);

  const copy = STR[lang];
  const timerLive = liveTimer(timerShot);
  const extraMode: "notes" | "timer" | null =
    drop || sessionActive || active ? null : meeting ? "notes" : timerShot.value && timerLive ? "timer" : null;
  const dropTitle = !drop
    ? ""
    : drop.phase === "over"
      ? copy.islaDropTitle
      : drop.phase === "upload"
        ? copy.islaUploading
        : drop.phase === "done"
          ? copy.islaUploaded
          : copy.islaDropFail;
  const dropNote = !drop ? "" : drop.phase === "over" ? copy.islaDropNote : drop.phase === "fail" ? drop.note || "" : drop.name;

  if (tasksOpen) {
    const pending = tasks.filter((task) => !task.hecha);
    const shown = tasks
      .filter((task) => !task.hecha || fresh.includes(task.id))
      .sort((a, b) => (a.activa && a.proxima ? a.proxima : "9").localeCompare(b.activa && b.proxima ? b.proxima : "9"));
    const today = new Date().toDateString();
    const bucket = (task: Tarea) =>
      !task.activa || !task.proxima ? "other" : new Date(task.proxima).toDateString() === today ? "today" : "next";
    const groups = [
      { id: "today", label: copy.islaGroupToday },
      { id: "next", label: copy.islaGroupNext },
      { id: "other", label: copy.islaGroupOther },
    ].map((group) => ({ ...group, items: shown.filter((task) => bucket(task) === group.id) }));
    let order = -1;
    const toggle = async (task: Tarea) => {
      lastTaskChange.current = Date.now();
      setTasks((prev) => prev.map((item) => (item.id === task.id ? { ...item, hecha: !item.hecha } : item)));
      await fetch(`/api/tareas/${task.id}`, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ hecha: !task.hecha }),
      }).catch(() => undefined);
      void loadTasks.current(false);
    };
    return (
      <div className="isla-wrap">
        <div
          ref={pill}
          className="isla-cluster"
          data-size="tasks"
          onPointerDown={onGrab}
          onPointerMove={onDrag}
          onPointerUp={onDrop}
          onPointerCancel={onDrop}
        >
          <div className="isla-tasks" data-closing={tasksClosing ? "on" : undefined} data-call={onCall ? "on" : undefined}>
            <div className="isla-tasks-head">
              <span className="isla-face">
                <Mascot pose={pose} kind={kind} compact={atlas} core={atlas} />
              </span>
              <span className="isla-text">
                <strong>
                  {copy.islaTasksTitle}
                  {onCall ? <span className="isla-live">●</span> : null}
                </strong>
                <span className="isla-line">
                  {pending.length === 1 ? copy.islaTasksOne : fill(copy.islaTasksCount, { count: String(pending.length) })}
                </span>
              </span>
              {onCall ? (
                <button
                  type="button"
                  className="isla-hang small"
                  aria-label={copy.hangUp}
                  title={copy.hangUp}
                  onPointerDown={(event) => event.stopPropagation()}
                  onClick={() => void window.pywebview?.api?.cancelar?.()}
                >
                  <HangUpIcon />
                </button>
              ) : null}
              <button
                type="button"
                className="isla-tasks-close"
                aria-label={copy.islaTasksClose}
                title={copy.islaTasksClose}
                onPointerDown={(event) => event.stopPropagation()}
                onClick={() => closeTasks.current()}
              >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                  <path d="M7 7l10 10M17 7 7 17" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" />
                </svg>
              </button>
            </div>
            <div className="isla-tasks-stats">
              {groups.map((group) => (
                <span key={group.id} data-group={group.id} className={group.items.length ? "" : "zero"}>
                  <b>{group.items.length}</b>
                  {group.label}
                </span>
              ))}
            </div>
            <div className="isla-tasks-list" onPointerDown={(event) => event.stopPropagation()} onWheel={() => { lastTaskChange.current = Date.now(); }}>
              {shown.length === 0 ? <p className="isla-tasks-empty">{copy.islaTasksEmpty}</p> : null}
              {groups.filter((group) => group.items.length).map((group) => (
                <section key={group.id} className="isla-tasks-group" data-group={group.id}>
                  <h3>
                    {group.label}
                    <em>{group.items.length}</em>
                  </h3>
                  <ul>
                    {group.items.map((task) => {
                      const when = task.activa ? nextParts(task.proxima, lang) : null;
                      const reminder = task.accion.tipo === "ninguna";
                      order += 1;
                      return (
                        <li
                          key={task.id}
                          data-kind={reminder ? "reminder" : "task"}
                          className={`isla-task${task.hecha ? " done" : ""}${fresh.includes(task.id) ? " fresh" : ""}${highlight === task.id ? " lit" : ""}`}
                          style={{ animationDelay: `${0.16 + Math.min(order, 9) * 0.045}s` }}
                        >
                          <button
                            type="button"
                            className="isla-task-check"
                            aria-label={task.hecha ? copy.tasksMarkUndo : copy.tasksMarkDone}
                            title={task.hecha ? copy.tasksMarkUndo : copy.tasksMarkDone}
                            onClick={() => void toggle(task)}
                          >
                            <DoneMark />
                          </button>
                          <span className="isla-task-body">
                            <strong>{task.titulo}</strong>
                            {task.nota ? <em>{task.nota}</em> : null}
                            <span className="isla-task-meta">
                              <i className="isla-task-kind">
                                {reminder ? <BellMark /> : <BoltMark />}
                                {reminder ? copy.tasksKindReminder : copy.tasksKindTask}
                              </i>
                              {!reminder && task.accion.valor ? <code className="isla-task-action">{task.accion.valor}</code> : null}
                              {task.repetir !== "una" ? <span>{describeTask(task, lang)}</span> : null}
                            </span>
                          </span>
                          {when ? (
                            <span className="isla-task-when" data-today={when.isToday ? "on" : undefined}>
                              <b>{when.time}</b>
                              <small>{when.day}</small>
                            </span>
                          ) : (
                            <span className="isla-task-when off">
                              <small>{task.activa ? copy.tasksNoNext : copy.tasksPaused}</small>
                            </span>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                </section>
              ))}
            </div>
            <div className="isla-tasks-foot">
              {onCall ? (
                <span ref={eq} className="viz-live" data-who={speaker || info.voz || "idle"} aria-hidden="true">
                  {Array.from({ length: 9 }, (_, index) => (
                    <i key={index} />
                  ))}
                </span>
              ) : null}
              <span>{onCall && line ? line : copy.islaTasksHint}</span>
            </div>
          </div>
        </div>
      </div>
    );
  }

  if (notesOpen) {
    return (
      <div className="isla-wrap">
        <div
          ref={pill}
          className="isla-cluster"
          data-size="tasks"
          onPointerDown={onGrab}
          onPointerMove={onDrag}
          onPointerUp={onDrop}
          onPointerCancel={onDrop}
        >
          <IslandNotes
            lang={lang}
            signal={notesSignal}
            closing={notesClosing}
            onClose={() => closeNotes.current()}
            onActivity={() => { notesSeen.current = Date.now(); }}
            live={onCall}
            hangUp={
              onCall ? (
                <button
                  type="button"
                  className="isla-hang small"
                  aria-label={copy.hangUp}
                  title={copy.hangUp}
                  onPointerDown={(event) => event.stopPropagation()}
                  onClick={() => void window.pywebview?.api?.cancelar?.()}
                >
                  <HangUpIcon />
                </button>
              ) : null
            }
            callBar={
              onCall ? (
                <>
                  <span ref={eq} className="viz-live" data-who={speaker || info.voz || "idle"} aria-hidden="true">
                    {Array.from({ length: 9 }, (_, index) => (
                      <i key={index} />
                    ))}
                  </span>
                  <span>{line || copy.islaNotesHint}</span>
                </>
              ) : null
            }
          />
        </div>
      </div>
    );
  }

  if (meetOpen && meeting) {
    const points = meeting.lista || [];
    const summing = meeting.fase === "resumiendo";
    return (
      <div className="isla-wrap">
        <div
          ref={pill}
          className="isla-cluster"
          data-size="tasks"
          onPointerDown={onGrab}
          onPointerMove={onDrag}
          onPointerUp={onDrop}
          onPointerCancel={onDrop}
        >
          <div className="isla-tasks isla-meet" data-closing={meetClosing ? "on" : undefined} data-phase={meeting.fase}>
            <div className="isla-tasks-head isla-meet-head">
              <span
                className="isla-meeting-icon big"
                role="button"
                tabIndex={0}
                data-writing={writing || summing ? "on" : undefined}
                aria-label={copy.meetingPanelClose}
                title={copy.meetingPanelClose}
                onPointerDown={(event) => event.stopPropagation()}
                onClick={() => closeMeet.current()}
              >
                <NotebookMark />
              </span>
              <span className="isla-text">
                <strong>
                  {copy.meetingPanelTitle}
                  {!summing ? <i className="meeting-rec" /> : null}
                </strong>
                <span className="isla-line">
                  {clock(meeting.transcurrido)} · {meeting.titulo}
                </span>
              </span>
              <button
                type="button"
                className="isla-extra-btn stop small"
                disabled={summing}
                aria-label={copy.meetingStop}
                title={copy.meetingStop}
                onPointerDown={(event) => event.stopPropagation()}
                onClick={() => {
                  void meetingAction({ accion: "detener" })
                    .then((value) => setMeeting(value))
                    .catch(() => undefined);
                }}
              >
                <StopMark />
              </button>
              <button
                type="button"
                className="isla-tasks-close"
                aria-label={copy.meetingPanelClose}
                title={copy.meetingPanelClose}
                onPointerDown={(event) => event.stopPropagation()}
                onClick={() => closeMeet.current()}
              >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                  <path d="M7 7l10 10M17 7 7 17" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" />
                </svg>
              </button>
            </div>
            <div className="isla-tasks-stats isla-meet-stats">
              <span data-group="today" className={meeting.puntos ? "" : "zero"}>
                <b>{meeting.puntos}</b>
                {copy.meetingStatPoints}
              </span>
              <span className={meeting.tramos ? "" : "zero"}>
                <b>{meeting.tramos ?? 0}</b>
                {copy.meetingStatHeard}
              </span>
            </div>
            <div ref={meetList} className="isla-tasks-list isla-meet-list" onPointerDown={(event) => event.stopPropagation()}>
              {points.length === 0 ? (
                <div className="isla-meet-empty">
                  <NotebookMark />
                  <p>{copy.meetingPanelEmpty}</p>
                </div>
              ) : (
                <ol>
                  {points.map((point, index) => (
                    <li
                      key={`${index}-${point.hora}`}
                      className={index === points.length - 1 && writing ? "fresh" : ""}
                      style={{ animationDelay: `${0.12 + Math.min(index, 8) * 0.04}s` }}
                    >
                      <span className="hora">{point.hora}</span>
                      <p>{point.texto}</p>
                    </li>
                  ))}
                </ol>
              )}
            </div>
            <div className="isla-tasks-foot isla-meet-foot">
              <span className="isla-meeting-level" data-phase={meeting.fase} aria-hidden="true" style={{ ["--lvl" as string]: String(Math.min(1, meeting.nivel)) }}>
                {Array.from({ length: 5 }, (_, index) => (
                  <i key={index} style={{ animationDelay: `${index * -0.17}s` }} />
                ))}
              </span>
              <span>{meeting.error || (summing ? copy.meetingPanelSumming : copy.meetingPanelHint)}</span>
            </div>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="isla-wrap">
      <div
        ref={pill}
        className="isla-cluster"
        data-call={sessionActive && !drop ? "on" : "off"}
        data-alert={alerting ? "on" : "off"}
        data-alert-kind={reminding ? "reminder" : undefined}
        data-drop={drop ? drop.phase : undefined}
        data-size={drop ? "drop" : extraMode ? extraMode : sessionActive || active ? "big" : activePlay ? "play" : "small"}
        data-ending={extraMode === "timer" && timerShot.value?.tipo === "temporizador" && timerLive && timerLive.seconds <= 10 ? "on" : undefined}
        onPointerDown={onGrab}
        onPointerMove={onDrag}
        onPointerUp={onDrop}
        onPointerCancel={onDrop}
      >
        <button
          type="button"
          className="isla"
          data-pose={pose}
          data-mic={info.mudo ? "off" : "on"}
          onClick={() => {
            if (dragged.current || opened.current) {
              dragged.current = false;
              opened.current = false;
              return;
            }
            void window.pywebview?.api?.abrir?.();
          }}
          aria-label={fill(STR[lang].openAssistant, { name })}
        >
          {drop ? (
            <span className="isla-drop" data-phase={drop.phase}>
              <span className="isla-drop-icon" aria-hidden="true">
                {drop.phase === "done" ? <DoneMark /> : <FileMark />}
              </span>
              <span className="isla-drop-text">
                <strong>{dropTitle}</strong>
                <span>{dropNote}</span>
              </span>
              {drop.phase === "upload" || drop.phase === "done" ? (
                <span className="isla-drop-meter">
                  <span className="isla-drop-bar">
                    <i style={{ width: `${drop.progress}%` }} />
                  </span>
                  <em>{drop.progress}%</em>
                </span>
              ) : null}
            </span>
          ) : extraMode === "notes" && meeting ? (
            <span className="isla-meeting" data-phase={meeting.fase} style={{ ["--lvl" as string]: String(Math.min(1, meeting.nivel)) }}>
              <span
                className="isla-meeting-icon"
                role="button"
                tabIndex={0}
                data-writing={writing || meeting.fase === "resumiendo" ? "on" : undefined}
                aria-label={copy.meetingOpenPanel}
                title={copy.meetingOpenPanel}
                onPointerDown={(event) => event.stopPropagation()}
                onClick={(event) => {
                  event.stopPropagation();
                  event.preventDefault();
                  openMeet();
                }}
              >
                <NotebookMark />
                {meeting.puntos > 0 ? <b className="isla-meeting-count">{meeting.puntos > 99 ? "99+" : meeting.puntos}</b> : null}
              </span>
              <span className="isla-text">
                <strong>
                  {meeting.fase === "resumiendo" ? copy.meetingSumming : copy.meetingLive}
                  {meeting.fase === "escuchando" ? <i className="meeting-rec" /> : null}
                </strong>
                <span className="isla-line">
                  {clock(meeting.transcurrido)} · {meeting.puntos === 1 ? copy.meetingOnePoint : fill(copy.meetingPoints, { count: String(meeting.puntos) })}
                </span>
              </span>
              <span className="isla-meeting-level" aria-hidden="true">
                {Array.from({ length: 5 }, (_, index) => (
                  <i key={index} style={{ animationDelay: `${index * -0.17}s` }} />
                ))}
              </span>
            </span>
          ) : extraMode === "timer" && timerShot.value && timerLive ? (
            <span className="isla-timer" data-kind={timerShot.value.tipo} data-paused={timerShot.value.pausado ? "on" : undefined}>
              <span className="isla-timer-ring" aria-hidden="true">
                <svg viewBox="0 0 44 44">
                  <circle cx="22" cy="22" r="18" className="track" />
                  <circle cx="22" cy="22" r="18" className="bar" strokeDasharray="113.1" strokeDashoffset={113.1 * (1 - timerLive.progress)} />
                </svg>
                {timerShot.value.tipo === "temporizador" ? (
                  <svg viewBox="0 0 24 24" className="isla-timer-glyph hourglass">
                    <path d="M7 4h10M7 20h10M8 4c0 4 8 4.5 8 8s-8 4-8 8M16 4c0 4-8 4.5-8 8s8 4 8 8" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
                    <path d="M10 18h4l-2-2.2Z" fill="currentColor" className="sand" />
                  </svg>
                ) : (
                  <svg viewBox="0 0 24 24" className="isla-timer-glyph stopwatch">
                    <path d="M12 12V7.5" stroke="currentColor" strokeWidth="2" strokeLinecap="round" className="hand" />
                    <circle cx="12" cy="12" r="1.6" fill="currentColor" />
                  </svg>
                )}
              </span>
              <span className="isla-text">
                <strong>{timerShot.value.titulo || (timerShot.value.tipo === "temporizador" ? copy.timerCountdown : copy.timerStopwatch)}</strong>
                <span className="isla-timer-digits">
                  {clock(timerLive.seconds, timerShot.value.tipo === "temporizador")}
                  {timerShot.value.pausado ? <em>{copy.timerPaused}</em> : null}
                </span>
              </span>
            </span>
          ) : activePlay && !onCall && !active && atlas ? (
            <NovaStage play={activePlay as NovaPlay | ContextPlay} />
          ) : activePlay && !onCall && !active ? (
            <span className="isla-playground" data-play={activePlay} aria-hidden="true">
              {contextPlay === "browser" ? (
                <span className="isla-browser-prop">
                  <i /><i /><i />
                  <b />
                </span>
              ) : null}
              <span className="isla-runner">
                <Mascot pose="idle" kind={kind} play={MASCOT_PLAY[activePlay as CritterPlay | ContextPlay]} />
                {contextPlay === "copy" ? <span className="isla-copy-box" /> : null}
                {activePlay === "knock" ? (
                  <span className="isla-knock-ripple">
                    <i /><i /><i />
                  </span>
                ) : null}
              </span>
            </span>
          ) : (
            <>
              <span className="isla-face">
                <Mascot pose={pose} kind={kind} compact={atlas} core={atlas} />
              </span>
              <span className="isla-text">
                <strong>
                  {reminding ? (info.status || "").match(/^([^:]{1,20}):/)?.[1] || STR[lang].reminderAlert : name}
                  {onCall ? <span className="isla-live">●</span> : null}
                </strong>
                <span className="isla-line">{line}</span>
              </span>
              <span className="isla-viz" aria-hidden="true">
                {onCall ? (
                  <span ref={eq} className="viz-live" data-who={speaker || info.voz || "idle"}>
                    {Array.from({ length: 9 }, (_, index) => (
                      <i key={index} />
                    ))}
                  </span>
                ) : (
                  <Viz pose={pose} />
                )}
              </span>
            </>
          )}
          <span key={pose} className="isla-flash" aria-hidden="true" />
        </button>
        {!alerting && !drop ? <button
          type="button"
          className={`isla-mic${info.mudo ? " off" : " on"}`}
          aria-pressed={!info.mudo}
          aria-label={info.mudo ? STR[lang].micUnmute : STR[lang].micMute}
          title={info.mudo ? STR[lang].micOff : STR[lang].micOn}
          onPointerDown={(event) => event.stopPropagation()}
          onClick={() => {
            const next = !info.mudo;
            setInfo((prev) => ({ ...prev, mudo: next }));
            void window.pywebview?.api?.silenciar?.(next);
          }}
        >
          {info.mudo ? <MicOffMark /> : <MicMark />}
        </button> : null}
        {extraMode === "timer" && timerShot.value ? (
          <button
            type="button"
            className="isla-extra-btn"
            aria-label={timerShot.value.pausado ? copy.timerResume : copy.timerPause}
            title={timerShot.value.pausado ? copy.timerResume : copy.timerPause}
            onPointerDown={(event) => event.stopPropagation()}
            onClick={() => {
              void timerAction({ accion: timerShot.value?.pausado ? "reanudar" : "pausar" })
                .then((value) => setTimerShot(snap(value)))
                .catch(() => undefined);
            }}
          >
            {timerShot.value.pausado ? <PlayMark /> : <PauseMark />}
          </button>
        ) : extraMode === "notes" && meeting ? (
          <button
            type="button"
            className="isla-extra-btn stop"
            disabled={meeting.fase === "resumiendo"}
            aria-label={copy.meetingStop}
            title={copy.meetingStop}
            onPointerDown={(event) => event.stopPropagation()}
            onClick={() => {
              void meetingAction({ accion: "detener" })
                .then((value) => setMeeting(value))
                .catch(() => undefined);
            }}
          >
            <StopMark />
          </button>
        ) : sessionActive || drop ? null : (
          <button
            type="button"
            className="isla-call"
            aria-label={STR[lang].listenNow}
            title={STR[lang].listenNow}
            onPointerDown={(event) => event.stopPropagation()}
            onClick={() => void window.pywebview?.api?.llamar?.()}
          >
            <CallMark />
          </button>
        )}
        {sessionActive && !drop ? (
          <button
            type="button"
            className="isla-hang"
            aria-label={STR[lang].hangUp}
            title={STR[lang].hangUp}
            onPointerDown={(event) => {
              event.stopPropagation();
              void window.pywebview?.api?.cancelar?.();
            }}
          >
            <HangUpIcon />
          </button>
        ) : null}
      </div>
    </div>
  );
}

function NovaStage({ play }: { play: NovaPlay | ContextPlay }) {
  return (
    <span className="isla-playground nova-stage" data-play={play} aria-hidden="true">
      {play === "glide" ? <span className="nova-trail" /> : null}
      {play === "scan" ? <span className="nova-beam" /> : null}
      {play === "pulse" || play === "nudge" ? (
        <span className="nova-rings">
          <i /><i /><i />
        </span>
      ) : null}
      {play === "warp" ? <span className="nova-flash" /> : null}
      {play === "browser" ? (
        <span className="nova-window">
          <i /><i /><i />
          <b /><b /><b />
          <em />
        </span>
      ) : null}
      {play === "copy" ? (
        <>
          <span className="nova-file" />
          <span className="nova-bits">
            {Array.from({ length: 7 }, (_, index) => (
              <i key={index} style={{ animationDelay: `${0.9 + index * 0.55}s` }} />
            ))}
          </span>
        </>
      ) : null}
      <span className="isla-runner nova-runner">
        <Mascot pose={NOVA_POSE[play]} kind="atlas" compact />
      </span>
    </span>
  );
}

type DropState = {
  phase: "over" | "upload" | "done" | "fail";
  progress: number;
  name: string;
  note?: string;
};

function FileMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M7 3.5h6.6L18.5 8.4V19c0 .8-.7 1.5-1.5 1.5H7c-.8 0-1.5-.7-1.5-1.5V5c0-.8.7-1.5 1.5-1.5Z" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" />
      <path d="M13.5 3.7V8.5h4.8" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" />
      <path className="isla-drop-arrow" d="M12 10.5v6m-2.6-2.6L12 16.5l2.6-2.6" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function PauseMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="7" y="6" width="3.6" height="12" rx="1.2" fill="currentColor" />
      <rect x="13.4" y="6" width="3.6" height="12" rx="1.2" fill="currentColor" />
    </svg>
  );
}

function PlayMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M8.5 5.8v12.4c0 .8.9 1.3 1.6.8l9-6.2c.6-.4.6-1.2 0-1.6l-9-6.2c-.7-.5-1.6 0-1.6.8Z" fill="currentColor" />
    </svg>
  );
}

function NotebookMark() {
  return (
    <svg viewBox="0 0 32 32" aria-hidden="true">
      <rect x="6" y="4" width="17" height="24" rx="3.5" className="pad" />
      <path d="M10 10.5h9" className="ln l1" />
      <path d="M10 15h9" className="ln l2" />
      <path d="M10 19.5h6" className="ln l3" />
      <g className="pen">
        <path d="m20.5 22.5 6.8-11.8 2.3 1.3-6.8 11.8-2.9 1.4.6-2.7Z" />
      </g>
    </svg>
  );
}

function StopMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="7" y="7" width="10" height="10" rx="2.2" fill="currentColor" />
    </svg>
  );
}

function BellMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M6.5 16.5V11a5.5 5.5 0 0 1 11 0v5.5l1.5 1.5H5l1.5-1.5ZM10 20.2a2.2 2.2 0 0 0 4 0" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinejoin="round" strokeLinecap="round" />
    </svg>
  );
}

function BoltMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M13.2 3 5.5 13.4h5.6L10.4 21l8.1-10.6h-5.7L13.2 3Z" fill="currentColor" />
    </svg>
  );
}

function DoneMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="m6.5 12.4 3.6 3.5 7.4-7.6" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function CallMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M6.6 3.8 8.9 3.3c.6-.1 1.2.2 1.4.8l1.1 2.9c.2.5.1 1.1-.4 1.5L9.4 9.8a12 12 0 0 0 4.8 4.8l1.3-1.6c.4-.5 1-.6 1.5-.4l2.9 1.1c.6.2.9.8.8 1.4l-.5 2.3c-.1.6-.7 1.1-1.3 1.1C10.6 18.5 5.5 13.4 5.5 5.1c0-.6.5-1.2 1.1-1.3Z"
        fill="currentColor"
      />
    </svg>
  );
}

function MicMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="9" y="3" width="6" height="11" rx="3" fill="none" stroke="currentColor" strokeWidth="1.8" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
    </svg>
  );
}

function MicOffMark() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="9" y="3" width="6" height="11" rx="3" fill="none" stroke="currentColor" strokeWidth="1.8" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M4 4l16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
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

function Viz({ pose }: { pose: Pose }) {
  if (pose === "alert") return <span className="viz-ping" />;
  if (pose === "transcribing" || pose === "talking")
    return (
      <span className="viz-eq">
        <i />
        <i />
        <i />
        <i />
        <i />
      </span>
    );
  if (pose === "thinking")
    return (
      <span className="viz-dots">
        <i />
        <i />
        <i />
      </span>
    );
  if (pose === "writing") return <span className="viz-type" />;
  if (pose === "working") return <span className="viz-gear" />;
  if (pose === "sleepy") return <span className="viz-zzz">z<b>z</b></span>;
  return <span className="viz-idle" />;
}
