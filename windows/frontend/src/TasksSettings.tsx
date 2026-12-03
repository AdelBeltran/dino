import { useCallback, useEffect, useState } from "react";
import { STR, fill, type Lang } from "./i18n";
import { describeTask, emptyTask, fetchTasks, formatNext, type ActionKind, type Repeat, type Tarea, type TareaDraft } from "./tasks";

const REPEATS: Repeat[] = ["una", "diario", "semana", "mes", "cron"];
const ACTIONS: ActionKind[] = ["ninguna", "programa", "cmd", "ia"];

export function TasksSettings({ lang }: { lang: Lang }) {
  const t = STR[lang];
  const [tasks, setTasks] = useState<Tarea[]>([]);
  const [view, setView] = useState<"pending" | "done">("pending");
  const [draft, setDraft] = useState<TareaDraft | null>(null);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [sureDelete, setSureDelete] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setTasks(await fetchTasks());
    } catch {
      /* el servidor todavía no responde */
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), 4000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const repeatLabel: Record<Repeat, string> = {
    una: t.tasksRepOnce,
    diario: t.tasksRepDaily,
    semana: t.tasksRepWeek,
    mes: t.tasksRepMonth,
    cron: t.tasksRepCron,
  };
  const actionLabel: Record<ActionKind, string> = { ninguna: t.tasksActNone, programa: t.tasksActProgram, cmd: t.tasksActCmd, ia: t.tasksActAi };
  const weekShort = t.tasksWeekShort.split(",");
  const shown = tasks.filter((task) => (view === "done" ? task.hecha : !task.hecha));

  const patch = (next: Partial<TareaDraft>) => setDraft((prev) => (prev ? { ...prev, ...next } : prev));

  async function save() {
    if (!draft) return;
    setSaving(true);
    setMessage(null);
    const { id, ...body } = draft;
    try {
      const response = await fetch(id ? `/api/tareas/${id}` : "/api/tareas", {
        method: id ? "PUT" : "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      const data = (await response.json()) as { detail?: string };
      if (!response.ok) {
        setMessage({ text: typeof data.detail === "string" ? data.detail : t.tasksFail, error: true });
        return;
      }
      setDraft(null);
      setMessage({ text: t.tasksSaved, error: false });
      await refresh();
    } catch {
      setMessage({ text: t.tasksFail, error: true });
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    if (!draft?.id) return;
    if (!sureDelete) {
      setSureDelete(true);
      return;
    }
    await fetch(`/api/tareas/${draft.id}`, { method: "DELETE" });
    setDraft(null);
    setSureDelete(false);
    await refresh();
  }

  async function toggleDone(task: Tarea) {
    await fetch(`/api/tareas/${task.id}`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ hecha: !task.hecha }),
    });
    await refresh();
  }

  async function testAction() {
    if (!draft?.id || testing) return;
    setTesting(true);
    setMessage({ text: draft.accion.tipo === "ia" ? t.tasksAiRunning : t.tasksTested, error: false });
    try {
      const response = await fetch(`/api/tareas/${draft.id}/probar`, { method: "POST" });
      const data = (await response.json()) as { resultado?: string; detail?: string };
      if (!response.ok) throw new Error(data.detail || t.tasksFail);
      setMessage({ text: `${t.tasksTested}${data.resultado ? `: ${data.resultado}` : ""}`, error: false });
      await refresh();
    } catch (exc) {
      setMessage({ text: exc instanceof Error ? exc.message : t.tasksFail, error: true });
    } finally {
      setTesting(false);
    }
  }

  async function pickProgram() {
    const native = window.pywebview?.api?.elegir_archivos;
    if (!native) return;
    const picked = await native();
    if (picked?.length) patch({ accion: { tipo: "programa", valor: picked[0] } });
  }

  if (draft) {
    const original = draft.id ? tasks.find((task) => task.id === draft.id) : undefined;
    return (
      <div className="task-editor">
        <p className="settings-section">
          {draft.id ? t.tasksEditTitle : t.tasksNew} · {draft.accion.tipo === "ninguna" ? t.tasksKindReminder : t.tasksKindTask}
        </p>
        <label className="settings-label" htmlFor="task-title">{t.tasksTitle}</label>
        <input id="task-title" value={draft.titulo} placeholder={t.tasksTitlePh} maxLength={160} autoFocus onChange={(event) => patch({ titulo: event.target.value })} />
        <label className="settings-label" htmlFor="task-note">{t.tasksNoteLabel}</label>
        <textarea id="task-note" rows={3} value={draft.nota} placeholder={t.tasksNotePh} onChange={(event) => patch({ nota: event.target.value })} />

        <p className="settings-label">{t.tasksRepeat}</p>
        <div className="segmented task-repeat" role="radiogroup" aria-label={t.tasksRepeat}>
          {REPEATS.map((value) => (
            <button key={value} type="button" role="radio" aria-checked={draft.repetir === value} className={draft.repetir === value ? "on" : ""} onClick={() => patch({ repetir: value })}>
              {repeatLabel[value]}
            </button>
          ))}
        </div>

        {draft.repetir !== "cron" ? (
          <div className="task-when">
            <div>
              <label className="settings-label" htmlFor="task-date">{draft.repetir === "una" ? t.tasksDate : t.tasksStart}</label>
              <input id="task-date" type="date" value={draft.fecha} onChange={(event) => patch({ fecha: event.target.value })} />
            </div>
            <div>
              <label className="settings-label" htmlFor="task-time">{t.tasksTime}</label>
              <input id="task-time" type="time" value={draft.hora} onChange={(event) => patch({ hora: event.target.value })} />
            </div>
          </div>
        ) : null}

        {draft.repetir === "semana" ? (
          <>
            <p className="settings-label">{t.tasksPickDays}</p>
            <div className="task-days week">
              {weekShort.map((label, index) => {
                const day = index + 1;
                const on = draft.dias.includes(day);
                return (
                  <button key={day} type="button" aria-pressed={on} className={on ? "on" : ""} title={t.tasksWeekNames.split(",")[index]} onClick={() => patch({ dias: on ? draft.dias.filter((item) => item !== day) : [...draft.dias, day] })}>
                    {label}
                  </button>
                );
              })}
            </div>
          </>
        ) : null}

        {draft.repetir === "mes" ? (
          <>
            <p className="settings-label">{t.tasksPickDays}</p>
            <div className="task-days month">
              {Array.from({ length: 31 }, (_, index) => index + 1).map((day) => {
                const on = draft.diasMes.includes(day);
                return (
                  <button key={day} type="button" aria-pressed={on} className={on ? "on" : ""} onClick={() => patch({ diasMes: on ? draft.diasMes.filter((item) => item !== day) : [...draft.diasMes, day] })}>
                    {day}
                  </button>
                );
              })}
            </div>
          </>
        ) : null}

        {draft.repetir === "cron" ? (
          <>
            <label className="settings-label" htmlFor="task-cron">{t.tasksCron}</label>
            <input id="task-cron" className="mono" value={draft.cron} placeholder="*/15 9-17 * * 1-5" spellCheck={false} onChange={(event) => patch({ cron: event.target.value })} />
            <div className="task-presets">
              {[
                ["0 * * * *", t.tasksCronHourly],
                ["0 8 * * 1-5", t.tasksCronWeekdays],
                ["0 9 1 * *", t.tasksCronMonthly],
              ].map(([expr, label]) => (
                <button key={expr} type="button" onClick={() => patch({ cron: expr })}>
                  {label} <code>{expr}</code>
                </button>
              ))}
            </div>
            <p className="settings-note">{t.tasksCronHelp}</p>
          </>
        ) : null}

        <p className="settings-label">{t.tasksAction}</p>
        <div className="segmented task-actions" role="radiogroup" aria-label={t.tasksAction}>
          {ACTIONS.map((value) => (
            <button key={value} type="button" role="radio" aria-checked={draft.accion.tipo === value} className={draft.accion.tipo === value ? "on" : ""} onClick={() => patch({ accion: { tipo: value, valor: value === draft.accion.tipo ? draft.accion.valor : "" } })}>
              {actionLabel[value]}
            </button>
          ))}
        </div>
        {draft.accion.tipo === "programa" ? (
          <div className="task-program">
            <input value={draft.accion.valor} placeholder={t.tasksProgramPh} spellCheck={false} onChange={(event) => patch({ accion: { tipo: "programa", valor: event.target.value } })} />
            {window.pywebview?.api?.elegir_archivos ? (
              <button type="button" className="upd-btn ghost" onClick={() => void pickProgram()}>{t.tasksPick}</button>
            ) : null}
          </div>
        ) : null}
        {draft.accion.tipo === "cmd" ? (
          <>
            <input className="mono task-cmd" value={draft.accion.valor} placeholder={t.tasksCmdPh} spellCheck={false} onChange={(event) => patch({ accion: { tipo: "cmd", valor: event.target.value } })} />
            <p className="settings-note">{t.tasksCmdNote}</p>
          </>
        ) : null}
        {draft.accion.tipo === "ia" ? (
          <>
            <textarea className="task-ai" value={draft.accion.valor} placeholder={t.tasksAiPh} rows={4} onChange={(event) => patch({ accion: { tipo: "ia", valor: event.target.value } })} />
            <p className="settings-note">{t.tasksAiNote}</p>
          </>
        ) : null}

        <div className="island-row task-active">
          <div>
            <p className="settings-section">{t.tasksActive}</p>
            <p className="settings-note">{t.tasksActiveNote}</p>
          </div>
          <button type="button" role="switch" aria-checked={draft.activa} aria-label={t.tasksActive} className={`island-switch${draft.activa ? " on" : ""}`} onClick={() => patch({ activa: !draft.activa })}>
            <span />
          </button>
        </div>

        {original?.ultimoResultado ? (
          <div className="task-last">
            <strong>{t.tasksLast}</strong>
            <pre>{original.ultimoResultado}</pre>
          </div>
        ) : null}

        <div className="task-buttons">
          <button type="button" className="upd-btn primary" disabled={saving || !draft.titulo.trim()} onClick={() => void save()}>{t.tasksSave}</button>
          <button type="button" className="upd-btn ghost" onClick={() => { setDraft(null); setSureDelete(false); setMessage(null); }}>{t.tasksCancel}</button>
          {draft.id && original?.accion.tipo !== "ninguna" ? (
            <button type="button" className="upd-btn ghost" disabled={testing} onClick={() => void testAction()}>{testing ? t.tasksAiRunning : t.tasksTest}</button>
          ) : null}
          {draft.id ? (
            <button type="button" className="upd-btn danger" onClick={() => void remove()}>{sureDelete ? t.tasksDeleteSure : t.tasksDelete}</button>
          ) : null}
        </div>
        {message ? <p className={`settings-note${message.error ? " error" : ""}`}>{message.text}</p> : null}
      </div>
    );
  }

  return (
    <div className="task-panel">
      <p className="settings-section">{t.settingsTabTasks}</p>
      <p className="settings-note">{t.tasksNote}</p>
      <div className="task-toolbar">
        <div className="segmented two" role="radiogroup" aria-label={t.settingsTabTasks}>
          {(["pending", "done"] as const).map((value) => (
            <button key={value} type="button" role="radio" aria-checked={view === value} className={view === value ? "on" : ""} onClick={() => setView(value)}>
              {value === "pending" ? t.tasksPending : t.tasksDone}
              <em>{tasks.filter((task) => (value === "done" ? task.hecha : !task.hecha)).length}</em>
            </button>
          ))}
        </div>
        <button type="button" className="upd-btn primary" onClick={() => { setMessage(null); setDraft(emptyTask()); }}>
          + {t.tasksNew}
        </button>
      </div>
      {shown.length === 0 ? <p className="task-empty">{t.tasksEmpty}</p> : null}
      <ul className="task-list">
        {shown.map((task) => (
          <li key={task.id} className={`task-row${task.hecha ? " done" : ""}${task.activa ? "" : " paused"}`}>
            <button type="button" className="task-check" aria-label={task.hecha ? t.tasksMarkUndo : t.tasksMarkDone} title={task.hecha ? t.tasksMarkUndo : t.tasksMarkDone} onClick={() => void toggleDone(task)}>
              <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6.5 12.4 3.6 3.5 7.4-7.6" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
            </button>
            <button type="button" className="task-body" onClick={() => { setMessage(null); setSureDelete(false); setDraft({ ...task }); }} title={t.tasksEditBtn}>
              <strong>{task.titulo}</strong>
              <span>{describeTask(task, lang)}</span>
              {task.nota ? <em>{task.nota}</em> : null}
              <small>
                {!task.activa ? t.tasksPaused : task.proxima ? fill(t.tasksNext, { when: formatNext(task.proxima, lang) }) : task.hecha ? "" : t.tasksNoNext}
                <b className={task.accion.tipo === "ninguna" ? "kind-reminder" : "kind-task"}>
                  {task.accion.tipo === "ninguna" ? t.tasksKindReminder : `${t.tasksKindTask} · ${actionLabel[task.accion.tipo]}`}
                </b>
              </small>
            </button>
          </li>
        ))}
      </ul>
      {message ? <p className={`settings-note${message.error ? " error" : ""}`}>{message.text}</p> : null}
    </div>
  );
}
