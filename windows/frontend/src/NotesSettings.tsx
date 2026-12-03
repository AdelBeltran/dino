import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { STR, fill, type Lang } from "./i18n";
import { clock, meetingAction, noteText, type MeetingState, type Nota } from "./timer";

const LOCALE: Record<Lang, string> = { es: "es-CO", en: "en-US", hi: "hi-IN" };

type Draft = { id?: string; titulo: string; carpeta: string; fecha: string; contenido: string };

function localNow() {
  const now = new Date();
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}T${pad(now.getHours())}:${pad(now.getMinutes())}`;
}

function when(iso: string, lang: Lang) {
  const moment = new Date(iso);
  if (Number.isNaN(moment.getTime())) return iso;
  return moment.toLocaleString(LOCALE[lang], { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });
}

type Tool = { id: string; label: string; title: string; run: () => void; block?: string };

function RichNote({ value, readOnly, placeholder, onChange, lang }: { value: string; readOnly: boolean; placeholder: string; onChange: (html: string) => void; lang: Lang }) {
  const t = STR[lang];
  const box = useRef<HTMLDivElement>(null);
  const last = useRef<string | null>(null);
  const [active, setActive] = useState<string[]>([]);

  useEffect(() => {
    const node = box.current;
    if (!node || value === last.current) return;
    const open = [...node.querySelectorAll("details")].map((item) => item.open);
    const atBottom = node.scrollHeight - node.scrollTop - node.clientHeight < 30;
    node.innerHTML = value;
    node.querySelectorAll("details").forEach((item, index) => { if (open[index]) item.open = true; });
    if (readOnly && atBottom && last.current !== null) node.scrollTop = node.scrollHeight;
    last.current = value;
  }, [value, readOnly]);

  const emit = () => {
    const html = box.current?.innerHTML || "";
    last.current = html;
    onChange(html);
  };
  const refreshActive = () => {
    const block = String(document.queryCommandValue("formatBlock") || "").toLowerCase();
    setActive(["bold", "italic", "underline", "strikeThrough", "insertUnorderedList", "insertOrderedList"].filter((cmd) => document.queryCommandState(cmd)).concat(block ? [block] : []));
  };
  const exec = (cmd: string, arg?: string) => {
    box.current?.focus();
    document.execCommand(cmd, false, arg);
    emit();
    refreshActive();
  };
  const block = (tag: string) => exec("formatBlock", String(document.queryCommandValue("formatBlock")).toLowerCase() === tag ? "p" : tag);
  const tools: (Tool | "|")[] = [
    { id: "h2", label: "H1", title: t.notesFmtTitle, run: () => block("h2"), block: "h2" },
    { id: "h3", label: "H2", title: t.notesFmtSubtitle, run: () => block("h3"), block: "h3" },
    "|",
    { id: "bold", label: "B", title: t.notesFmtBold, run: () => exec("bold") },
    { id: "italic", label: "I", title: t.notesFmtItalic, run: () => exec("italic") },
    { id: "underline", label: "U", title: t.notesFmtUnderline, run: () => exec("underline") },
    { id: "strikeThrough", label: "S", title: t.notesFmtStrike, run: () => exec("strikeThrough") },
    "|",
    { id: "insertUnorderedList", label: "•", title: t.notesFmtBullets, run: () => exec("insertUnorderedList") },
    { id: "insertOrderedList", label: "1.", title: t.notesFmtNumbers, run: () => exec("insertOrderedList") },
    { id: "blockquote", label: "❝", title: t.notesFmtQuote, run: () => block("blockquote"), block: "blockquote" },
    "|",
    { id: "clear", label: "⌫", title: t.notesFmtClear, run: () => { exec("removeFormat"); exec("formatBlock", "p"); } },
  ];

  return (
    <div className={`note-rich${readOnly ? " readonly" : ""}`}>
      {!readOnly ? (
        <div className="note-tools" role="toolbar">
          {tools.map((tool, index) =>
            tool === "|" ? (
              <i key={`sep-${index}`} />
            ) : (
              <button
                key={tool.id}
                type="button"
                data-tool={tool.id}
                className={active.includes(tool.block || tool.id) ? "on" : ""}
                title={tool.title}
                aria-label={tool.title}
                onMouseDown={(event) => event.preventDefault()}
                onClick={tool.run}
              >
                {tool.label}
              </button>
            ),
          )}
        </div>
      ) : null}
      <div
        ref={box}
        id="note-body"
        className="note-doc"
        contentEditable={!readOnly}
        suppressContentEditableWarning
        data-placeholder={placeholder}
        onFocus={() => document.execCommand("defaultParagraphSeparator", false, "p")}
        onInput={emit}
        onKeyUp={refreshActive}
        onMouseUp={refreshActive}
      />
    </div>
  );
}

export function NotesSettings({ lang }: { lang: Lang }) {
  const t = STR[lang];
  const [items, setItems] = useState<Nota[]>([]);
  const [order, setOrder] = useState<"nombre" | "fecha">("nombre");
  const [query, setQuery] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [sure, setSure] = useState(false);
  const [meeting, setMeeting] = useState<MeetingState | null>(null);
  const [withMic, setWithMic] = useState(true);
  const [busy, setBusy] = useState(false);
  const draftRef = useRef<Draft | null>(null);
  draftRef.current = draft;

  const refresh = useCallback(async () => {
    try {
      const params = new URLSearchParams({ orden: order });
      if (query.trim()) params.set("q", query.trim());
      const [listed, live] = await Promise.all([
        fetch(`/api/notas?${params}`, { cache: "no-store" }).then((response) => response.json() as Promise<{ notas?: Nota[] }>),
        fetch("/api/reunion", { cache: "no-store" }).then((response) => response.json() as Promise<{ reunion?: MeetingState | null }>),
      ]);
      const notes = listed.notas || [];
      setItems(notes);
      setMeeting(live.reunion || null);
      const open = draftRef.current;
      if (open?.id && live.reunion?.nota === open.id) {
        const fresh = notes.find((item) => item.id === open.id);
        if (fresh) setDraft({ ...open, contenido: fresh.contenido });
      }
    } catch {
      /* el servidor todavía no responde */
    }
  }, [order, query]);

  useEffect(() => {
    const first = window.setTimeout(() => void refresh(), query ? 220 : 0);
    const poll = window.setInterval(() => void refresh(), 3000);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(poll);
    };
  }, [refresh, query]);

  const folders = useMemo(() => {
    const counts = new Map<string, number>();
    items.forEach((item) => counts.set(item.carpeta || "", (counts.get(item.carpeta || "") || 0) + 1));
    return [...counts.entries()].sort((a, b) => a[0].localeCompare(b[0], undefined, { sensitivity: "base" }));
  }, [items]);
  const shown = folder === null ? items : items.filter((item) => (item.carpeta || "") === folder);

  async function save() {
    if (!draft) return;
    setBusy(true);
    setMessage(null);
    const { id, ...body } = draft;
    try {
      const response = await fetch(id ? `/api/notas/${id}` : "/api/notas", {
        method: id ? "PUT" : "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ...body, fecha: body.fecha.replace("T", " ") }),
      });
      const data = (await response.json()) as { detail?: string };
      if (!response.ok) {
        setMessage({ text: typeof data.detail === "string" ? data.detail : t.notesFail, error: true });
        return;
      }
      setDraft(null);
      setMessage({ text: t.notesSaved, error: false });
      await refresh();
    } catch {
      setMessage({ text: t.notesFail, error: true });
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!draft?.id) return;
    if (!sure) {
      setSure(true);
      return;
    }
    await fetch(`/api/notas/${draft.id}`, { method: "DELETE" });
    setDraft(null);
    setSure(false);
    await refresh();
  }

  async function toggleMeeting() {
    setBusy(true);
    setMessage(null);
    try {
      setMeeting(await meetingAction(meeting ? { accion: "detener" } : { accion: "iniciar", microfono: withMic }));
      await refresh();
    } catch (exc) {
      setMessage({ text: (exc instanceof Error && exc.message) || t.notesFail, error: true });
    } finally {
      setBusy(false);
    }
  }

  const meetingCard = (
    <div className={`meeting-card${meeting ? " live" : ""}`} data-phase={meeting?.fase}>
      <div className="meeting-icon" aria-hidden="true">
        <svg viewBox="0 0 24 24">
          <rect x="5" y="3.5" width="12" height="17" rx="2.5" fill="none" stroke="currentColor" strokeWidth="1.7" />
          <path className="meeting-lines" d="M8 8h6M8 11.5h6M8 15h3.5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
          <path className="meeting-pen" d="m15.5 17.5 4.6-8.2 1.6.9-4.6 8.2-2 .9.4-1.8Z" fill="currentColor" />
        </svg>
      </div>
      <div className="meeting-text">
        <strong>
          {meeting ? (meeting.fase === "resumiendo" ? t.meetingSumming : t.meetingLive) : t.meetingStart}
          {meeting && meeting.fase === "escuchando" ? <i className="meeting-rec" /> : null}
        </strong>
        <span>
          {meeting
            ? `${meeting.titulo} · ${clock(meeting.transcurrido)} · ${meeting.puntos === 1 ? t.meetingOnePoint : fill(t.meetingPoints, { count: String(meeting.puntos) })}`
            : t.meetingHelp}
        </span>
        {meeting?.ultimo ? <em>“{meeting.ultimo}”</em> : null}
        {meeting?.error ? <em className="error">{meeting.error}</em> : null}
      </div>
      <div className="meeting-actions">
        {!meeting ? (
          <label className="meeting-mic">
            <input type="checkbox" checked={withMic} onChange={(event) => setWithMic(event.target.checked)} />
            {t.meetingMic}
          </label>
        ) : null}
        <button
          type="button"
          className={`upd-btn ${meeting ? "danger" : "primary"}`}
          disabled={busy || meeting?.fase === "resumiendo"}
          onClick={() => void toggleMeeting()}
        >
          {meeting ? t.meetingStop : t.meetingStart}
        </button>
      </div>
    </div>
  );

  if (draft) {
    const recording = Boolean(draft.id && meeting?.nota === draft.id);
    return (
      <div className="task-editor note-editor">
        <p className="settings-section">{draft.id ? draft.titulo || t.notesTitle : t.notesNew}</p>
        {recording ? <p className="settings-note">{t.meetingReadOnly}</p> : null}
        <label className="settings-label" htmlFor="note-title">{t.notesTitle}</label>
        <input id="note-title" value={draft.titulo} maxLength={160} placeholder={t.notesTitlePh} autoFocus onChange={(event) => setDraft({ ...draft, titulo: event.target.value })} />
        <div className="task-when">
          <div>
            <label className="settings-label" htmlFor="note-folder">{t.notesFolder}</label>
            <input id="note-folder" list="note-folders" value={draft.carpeta} maxLength={60} placeholder={t.notesFolderPh} onChange={(event) => setDraft({ ...draft, carpeta: event.target.value })} />
            <datalist id="note-folders">
              {folders.filter(([name]) => name).map(([name]) => <option key={name} value={name} />)}
            </datalist>
          </div>
          <div>
            <label className="settings-label" htmlFor="note-date">{t.notesDate}</label>
            <input id="note-date" type="datetime-local" value={draft.fecha} onChange={(event) => setDraft({ ...draft, fecha: event.target.value })} />
          </div>
        </div>
        <label className="settings-label" htmlFor="note-body">{t.notesContent}</label>
        <RichNote
          key={draft.id || "new"}
          lang={lang}
          value={draft.contenido}
          readOnly={recording}
          placeholder={t.notesContentPh}
          onChange={(html) => setDraft((prev) => (prev ? { ...prev, contenido: html } : prev))}
        />
        <div className="task-buttons">
          <button type="button" className="upd-btn primary" disabled={busy || recording || !(draft.titulo.trim() || draft.contenido.trim())} onClick={() => void save()}>{t.notesSave}</button>
          <button type="button" className="upd-btn ghost" onClick={() => { setDraft(null); setSure(false); setMessage(null); }}>{t.notesCancel}</button>
          {draft.id && !recording ? (
            <button type="button" className="upd-btn danger" onClick={() => void remove()}>{sure ? t.notesDeleteSure : t.notesDelete}</button>
          ) : null}
        </div>
        {message ? <p className={`settings-note${message.error ? " error" : ""}`}>{message.text}</p> : null}
      </div>
    );
  }

  return (
    <div className="task-panel notes-panel">
      <p className="settings-section">{t.settingsTabNotes}</p>
      <p className="settings-note">{t.notesNote}</p>
      {meetingCard}
      <div className="notes-toolbar">
        <div className="notes-search">
          <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.8" /><path d="m16 16 4 4" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" /></svg>
          <input value={query} placeholder={t.notesSearch} onChange={(event) => setQuery(event.target.value)} />
        </div>
        <div className="segmented two" role="radiogroup">
          {(["nombre", "fecha"] as const).map((value) => (
            <button key={value} type="button" role="radio" aria-checked={order === value} className={order === value ? "on" : ""} onClick={() => setOrder(value)}>
              {value === "nombre" ? t.notesSortName : t.notesSortDate}
            </button>
          ))}
        </div>
        <button type="button" className="upd-btn primary" onClick={() => { setMessage(null); setDraft({ titulo: "", carpeta: folder || "", fecha: localNow(), contenido: "" }); }}>
          + {t.notesNew}
        </button>
      </div>
      {folders.length > 1 || folders.some(([name]) => name) ? (
        <div className="notes-folders">
          <button type="button" className={folder === null ? "on" : ""} onClick={() => setFolder(null)}>
            {t.notesAll} <em>{items.length}</em>
          </button>
          {folders.map(([name, count]) => (
            <button key={name || "-"} type="button" className={folder === name ? "on" : ""} onClick={() => setFolder(name)}>
              {name || t.notesNoFolder} <em>{count}</em>
            </button>
          ))}
        </div>
      ) : null}
      {shown.length === 0 ? <p className="task-empty">{query ? t.notesNoResults : t.notesEmpty}</p> : null}
      <ul className="notes-list">
        {shown.map((item) => (
          <li key={item.id}>
            <button
              type="button"
              className={`note-row${meeting?.nota === item.id ? " live" : ""}`}
              onClick={() => {
                setMessage(null);
                setSure(false);
                setDraft({ id: item.id, titulo: item.titulo, carpeta: item.carpeta || "", fecha: (item.fecha || localNow()).slice(0, 16), contenido: item.contenido || "" });
              }}
            >
              <span className="note-head">
                <strong>{item.titulo}</strong>
                {item.carpeta ? <b>{item.carpeta}</b> : null}
                {meeting?.nota === item.id ? <i className="meeting-rec" /> : null}
              </span>
              <span className="note-excerpt">{noteText(item.extracto || item.contenido || "").slice(0, 220)}</span>
              <small>
                {when(item.fecha, lang)}
                {item.actualizada && item.actualizada !== item.creada ? ` · ${fill(t.notesUpdated, { when: when(item.actualizada, lang) })}` : ""}
                {` · ${fill(t.notesChars, { count: String(noteText(item.contenido || "").length) })}`}
              </small>
            </button>
          </li>
        ))}
      </ul>
      {message ? <p className={`settings-note${message.error ? " error" : ""}`}>{message.text}</p> : null}
    </div>
  );
}
