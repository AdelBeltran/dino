import { useCallback, useEffect, useState } from "react";
import { STR, type Lang } from "./i18n";
import { clock, fetchTimer, liveTimer, snap, timerAction, type Snapshot, type TimerState } from "./timer";

const PRESETS = [1, 5, 10, 15, 25, 30, 45, 60];

export function TimerSettings({ lang }: { lang: Lang }) {
  const t = STR[lang];
  const [shot, setShot] = useState<Snapshot<TimerState | null>>(snap(null));
  const [, setTick] = useState(0);
  const [kind, setKind] = useState<"temporizador" | "cronometro">("temporizador");
  const [hours, setHours] = useState(0);
  const [minutes, setMinutes] = useState(5);
  const [seconds, setSeconds] = useState(0);
  const [title, setTitle] = useState("");
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setShot(snap(await fetchTimer()));
    } catch {
      /* el servidor todavía no responde */
    }
  }, []);

  useEffect(() => {
    void refresh();
    const poll = window.setInterval(() => void refresh(), 2000);
    const tick = window.setInterval(() => setTick((value) => value + 1), 250);
    return () => {
      window.clearInterval(poll);
      window.clearInterval(tick);
    };
  }, [refresh]);

  async function act(body: Record<string, unknown>) {
    setBusy(true);
    setError("");
    try {
      setShot(snap(await timerAction(body)));
    } catch (exc) {
      setError((exc instanceof Error && exc.message) || t.timerFail);
      void refresh();
    } finally {
      setBusy(false);
    }
  }

  const live = liveTimer(shot);
  const item = shot.value;

  if (item && live) {
    const countdown = item.tipo === "temporizador";
    const radius = 84;
    const around = 2 * Math.PI * radius;
    return (
      <div className="timer-panel">
        <p className="settings-section">{countdown ? t.timerCountdown : t.timerStopwatch}</p>
        <div className={`timer-live${item.pausado ? " paused" : ""}${countdown && live.seconds <= 10 ? " ending" : ""}`} data-kind={item.tipo}>
          <svg viewBox="0 0 200 200" className="timer-ring" aria-hidden="true">
            <circle cx="100" cy="100" r={radius} className="track" />
            <circle
              cx="100"
              cy="100"
              r={radius}
              className="bar"
              strokeDasharray={around}
              strokeDashoffset={around * (1 - live.progress)}
            />
            {!countdown ? <circle cx="100" cy="100" r="4" className="hub" /> : null}
          </svg>
          <div className="timer-readout">
            <small>{item.pausado ? t.timerPaused : countdown ? t.timerLeft : t.timerElapsed}</small>
            <strong>{clock(live.seconds, countdown)}</strong>
            {item.titulo ? <span>{item.titulo}</span> : null}
          </div>
        </div>
        {item.nota ? <p className="timer-note">{item.nota}</p> : null}
        <div className="task-buttons timer-buttons">
          {item.pausado ? (
            <button type="button" className="upd-btn primary" disabled={busy} onClick={() => void act({ accion: "reanudar" })}>{t.timerResume}</button>
          ) : (
            <button type="button" className="upd-btn primary" disabled={busy} onClick={() => void act({ accion: "pausar" })}>{t.timerPause}</button>
          )}
          <button type="button" className="upd-btn danger" disabled={busy} onClick={() => void act({ accion: "detener" })}>{t.timerStop}</button>
        </div>
        <p className="settings-note">{t.timerOnlyOne}</p>
        {error ? <p className="settings-note error">{error}</p> : null}
      </div>
    );
  }

  const total = hours * 3600 + minutes * 60 + seconds;
  const number = (value: string, max: number) => Math.min(max, Math.max(0, Math.floor(Number(value) || 0)));

  return (
    <div className="timer-panel">
      <p className="settings-section">{t.settingsTabTimer}</p>
      <p className="settings-note">{t.timerNote}</p>
      <div className="segmented two timer-kind" role="radiogroup" aria-label={t.settingsTabTimer}>
        {(["temporizador", "cronometro"] as const).map((value) => (
          <button key={value} type="button" role="radio" aria-checked={kind === value} className={kind === value ? "on" : ""} onClick={() => setKind(value)}>
            {value === "temporizador" ? t.timerCountdown : t.timerStopwatch}
          </button>
        ))}
      </div>

      {kind === "temporizador" ? (
        <>
          <div className="timer-fields">
            {[
              [t.timerHours, hours, setHours, 23],
              [t.timerMinutes, minutes, setMinutes, 59],
              [t.timerSeconds, seconds, setSeconds, 59],
            ].map(([label, value, set, max]) => (
              <label key={label as string}>
                <span>{label as string}</span>
                <input
                  type="number"
                  min={0}
                  max={max as number}
                  value={String(value).padStart(2, "0")}
                  onChange={(event) => (set as (value: number) => void)(number(event.target.value, max as number))}
                />
              </label>
            ))}
          </div>
          <div className="task-presets timer-presets">
            {PRESETS.map((value) => (
              <button
                key={value}
                type="button"
                className={total === value * 60 ? "on" : ""}
                onClick={() => {
                  setHours(Math.floor(value / 60));
                  setMinutes(value % 60);
                  setSeconds(0);
                }}
              >
                {value} min
              </button>
            ))}
          </div>
        </>
      ) : null}

      <div className="task-editor timer-form">
        <label className="settings-label" htmlFor="timer-title">{t.timerTitle}</label>
        <input id="timer-title" value={title} maxLength={120} placeholder={t.timerTitlePh} onChange={(event) => setTitle(event.target.value)} />
        {kind === "temporizador" ? (
          <>
            <label className="settings-label" htmlFor="timer-note">{t.timerNoteLabel}</label>
            <textarea id="timer-note" rows={2} value={note} placeholder={t.timerNotePh} onChange={(event) => setNote(event.target.value)} />
          </>
        ) : null}
      </div>
      <div className="task-buttons">
        <button
          type="button"
          className="upd-btn primary timer-go"
          disabled={busy}
          onClick={() => {
            if (kind === "temporizador" && total < 1) {
              setError(t.timerNeedTime);
              return;
            }
            void act({ accion: "iniciar", tipo: kind, segundos: total, titulo: title, nota: kind === "temporizador" ? note : "" });
          }}
        >
          ▶ {t.timerStart}
        </button>
      </div>
      {error ? <p className="settings-note error">{error}</p> : null}
    </div>
  );
}
