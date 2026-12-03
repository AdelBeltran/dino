import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { STR, fill, type Lang } from "./i18n";
import { noteText, type Nota } from "./timer";

const LOCALE: Record<Lang, string> = { es: "es-CO", en: "en-US", hi: "hi-IN" };

export type NotesSignal = { t?: number; resalta?: string; orden?: string };

function shortWhen(iso: string, lang: Lang) {
  const moment = new Date(iso);
  if (Number.isNaN(moment.getTime())) return "";
  const today = new Date().toDateString() === moment.toDateString();
  return today
    ? moment.toLocaleTimeString(LOCALE[lang], { hour: "2-digit", minute: "2-digit" })
    : moment.toLocaleDateString(LOCALE[lang], { day: "numeric", month: "short" });
}

export function IslandNotes({
  lang,
  signal,
  closing,
  onClose,
  onActivity,
  live,
  hangUp,
  callBar,
}: {
  lang: Lang;
  signal: NotesSignal;
  closing: boolean;
  onClose: () => void;
  onActivity: () => void;
  live: boolean;
  hangUp: ReactNode;
  callBar: ReactNode;
}) {
  const t = STR[lang];
  const [notes, setNotes] = useState<Nota[]>([]);
  const [order, setOrder] = useState<"nombre" | "fecha">(signal.orden === "fecha" ? "fecha" : "nombre");
  const [folder, setFolder] = useState<string | null>(null);
  const [reading, setReading] = useState<string | null>(null);
  const [sure, setSure] = useState("");
  const [lit, setLit] = useState(signal.resalta || "");
  const [loaded, setLoaded] = useState(false);
  const list = useRef<HTMLDivElement>(null);
  const sureTimer = useRef(0);

  const load = useCallback(async () => {
    try {
      const response = await fetch(`/api/notas?orden=${order}`, { cache: "no-store" });
      if (!response.ok) return;
      const data = (await response.json()) as { notas?: Nota[] };
      setNotes(data.notas || []);
      setLoaded(true);
    } catch {
      /* el servidor todavía no responde */
    }
  }, [order]);

  useEffect(() => {
    void load();
    const poll = window.setInterval(() => void load(), 2000);
    return () => window.clearInterval(poll);
  }, [load]);

  useEffect(() => {
    if (signal.orden === "fecha" || signal.orden === "nombre") setOrder(signal.orden);
    setLit(signal.resalta || "");
    if (signal.resalta) setFolder(null);
  }, [signal]);

  useEffect(() => {
    if (!lit || reading) return undefined;
    const spot = window.setTimeout(() => {
      list.current?.querySelector(`[data-id="${CSS.escape(lit)}"]`)?.scrollIntoView({ block: "center", behavior: "smooth" });
    }, 120);
    const fade = window.setTimeout(() => setLit(""), 6000);
    return () => {
      window.clearTimeout(spot);
      window.clearTimeout(fade);
    };
  }, [lit, reading, notes.length]);

  useEffect(() => {
    if (reading && loaded && !notes.some((item) => item.id === reading)) setReading(null);
  }, [notes, reading, loaded]);

  const folders = useMemo(() => {
    const counts = new Map<string, number>();
    notes.forEach((item) => counts.set(item.carpeta || "", (counts.get(item.carpeta || "") || 0) + 1));
    return [...counts.entries()].sort((a, b) => a[0].localeCompare(b[0], undefined, { sensitivity: "base" }));
  }, [notes]);
  const shown = folder === null ? notes : notes.filter((item) => (item.carpeta || "") === folder);
  const open = reading ? notes.find((item) => item.id === reading) : undefined;

  const askDelete = async (id: string) => {
    onActivity();
    window.clearTimeout(sureTimer.current);
    if (sure !== id) {
      setSure(id);
      sureTimer.current = window.setTimeout(() => setSure(""), 3500);
      return;
    }
    setSure("");
    setNotes((prev) => prev.filter((item) => item.id !== id));
    if (reading === id) setReading(null);
    await fetch(`/api/notas/${id}`, { method: "DELETE" }).catch(() => undefined);
    void load();
  };

  const trash = (id: string) => (
    <button
      type="button"
      className={`isla-note-del${sure === id ? " sure" : ""}`}
      aria-label={sure === id ? t.islaNotesSure : t.islaNotesDelete}
      title={sure === id ? t.islaNotesSure : t.islaNotesDelete}
      onClick={(event) => {
        event.stopPropagation();
        void askDelete(id);
      }}
    >
      {sure === id ? <span>{t.islaNotesSure}</span> : null}
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12M10.5 10.5v6M13.5 10.5v6" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </button>
  );

  return (
    <div className="isla-tasks isla-notes" data-closing={closing ? "on" : undefined}>
      <div className="isla-tasks-head isla-notes-head">
        {open ? (
          <button type="button" className="isla-tasks-close isla-notes-back" aria-label={t.islaNotesBack} title={t.islaNotesBack} onPointerDown={(event) => event.stopPropagation()} onClick={() => { onActivity(); setReading(null); }}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M14.5 6 8.5 12l6 6" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          </button>
        ) : (
          <span className="isla-notes-icon" aria-hidden="true">
            <svg viewBox="0 0 32 32">
              <rect x="7" y="4" width="18" height="24" rx="3.5" className="pad" />
              <path d="M7 9h-2M7 14h-2M7 19h-2M7 24h-2" className="ring" />
              <path d="M11.5 10.5h9M11.5 15h9M11.5 19.5h6" className="ln" />
            </svg>
          </span>
        )}
        <span className="isla-text">
          <strong>
            {open ? open.titulo : t.islaNotesTitle}
            {live ? <span className="isla-live">●</span> : null}
          </strong>
          <span className="isla-line">
            {open
              ? [open.carpeta, shortWhen(open.fecha, lang)].filter(Boolean).join(" · ")
              : notes.length === 1
                ? t.islaNotesOne
                : fill(t.islaNotesCount, { count: String(notes.length) })}
          </span>
        </span>
        {open ? trash(open.id) : null}
        {hangUp}
        <button type="button" className="isla-tasks-close" aria-label={t.islaTasksClose} title={t.islaTasksClose} onPointerDown={(event) => event.stopPropagation()} onClick={onClose}>
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M7 7l10 10M17 7 7 17" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" />
          </svg>
        </button>
      </div>

      {open ? (
        <div className="isla-tasks-list isla-notes-read" onPointerDown={(event) => event.stopPropagation()} onScroll={onActivity}>
          <div className="note-doc" dangerouslySetInnerHTML={{ __html: open.contenido || `<p><em>${t.islaNotesBlank}</em></p>` }} />
        </div>
      ) : (
        <>
          <div className="isla-notes-bar" onPointerDown={(event) => event.stopPropagation()}>
            <div className="isla-notes-sort" role="radiogroup">
              {(["nombre", "fecha"] as const).map((value) => (
                <button key={value} type="button" role="radio" aria-checked={order === value} className={order === value ? "on" : ""} onClick={() => { onActivity(); setOrder(value); }}>
                  {value === "nombre" ? t.notesSortName : t.notesSortDate}
                </button>
              ))}
            </div>
            {folders.length > 1 || folders.some(([name]) => name) ? (
              <div className="isla-notes-folders" onWheel={(event) => { event.currentTarget.scrollLeft += event.deltaY; }}>
                <button type="button" className={folder === null ? "on" : ""} onClick={() => { onActivity(); setFolder(null); }}>
                  {t.notesAll} <em>{notes.length}</em>
                </button>
                {folders.map(([name, count]) => (
                  <button key={name || "-"} type="button" className={folder === name ? "on" : ""} onClick={() => { onActivity(); setFolder(name); }}>
                    {name || t.notesNoFolder} <em>{count}</em>
                  </button>
                ))}
              </div>
            ) : null}
          </div>
          <div ref={list} className="isla-tasks-list isla-notes-list" onPointerDown={(event) => event.stopPropagation()} onScroll={onActivity}>
            {loaded && shown.length === 0 ? <p className="isla-tasks-empty">{t.islaNotesEmpty}</p> : null}
            <ul>
              {shown.map((item, index) => (
                <li
                  key={item.id}
                  data-id={item.id}
                  className={`isla-note${lit === item.id ? " lit" : ""}`}
                  style={{ animationDelay: `${0.14 + Math.min(index, 9) * 0.04}s` }}
                >
                  <button type="button" className="isla-note-open" onClick={() => { onActivity(); setSure(""); setReading(item.id); }}>
                    <span className="isla-note-top">
                      <strong>{item.titulo}</strong>
                      <small>{shortWhen(item.fecha, lang)}</small>
                    </span>
                    <span className="isla-note-excerpt">{noteText(item.contenido || "").slice(0, 160) || t.islaNotesBlank}</span>
                    {item.carpeta ? <b className="isla-note-folder">{item.carpeta}</b> : null}
                  </button>
                  {trash(item.id)}
                </li>
              ))}
            </ul>
          </div>
        </>
      )}
      <div className="isla-tasks-foot">
        {callBar || <span>{open ? t.islaNotesReadHint : t.islaNotesHint}</span>}
      </div>
    </div>
  );
}
