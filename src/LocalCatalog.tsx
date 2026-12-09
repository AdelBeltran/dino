import { Fragment, useMemo, useRef, useState, type ReactNode } from "react";
import { STR, fill, type Lang } from "./i18n";

/** Una voz (TTS) u oído (STT) local del catálogo que devuelve /api/local/voz o /api/local/oido. */
export type CatalogRow = {
  id: string;
  nombre: string;
  idiomas: string[];
  genero: string;
  motor: string;
  bytes: number;
  instalado: boolean;
  recomendado: boolean;
  estado: string;
  porcentaje: number;
  recibidos: number;
  orden: string;
};

/** Estado de descarga de la voz o del oído, con el catálogo si el backend lo manda. */
export type LocalPiece = {
  estado: string;
  instalado: boolean;
  bytes: number;
  recibidos: number;
  porcentaje: number;
  orden: string;
  id: string;
  elegido: string;
  catalogo: CatalogRow[];
};

type RawRow = Record<string, unknown>;

function text(value: unknown) {
  return typeof value === "string" ? value : value === undefined || value === null ? "" : String(value);
}

function asRow(item: RawRow): CatalogRow {
  const langs = Array.isArray(item.idiomas)
    ? item.idiomas.map(text).filter(Boolean)
    : text(item.idioma)
      ? [text(item.idioma)]
      : [];
  return {
    id: text(item.id),
    nombre: text(item.nombre) || text(item.id),
    idiomas: langs,
    genero: text(item.genero),
    motor: text(item.motor),
    bytes: Number(item.bytes || 0),
    instalado: Boolean(item.instalada ?? item.instalado),
    recomendado: Boolean(item.recomendada ?? item.recomendado),
    estado: text(item.estado),
    porcentaje: Number(item.porcentaje || 0),
    recibidos: Number(item.recibidos || 0),
    orden: text(item.orden),
  };
}

/** Normaliza la respuesta de /api/local/voz u /api/local/oido (con o sin `catalogo`). */
export function asPiece(data: Record<string, unknown> | null | undefined): LocalPiece {
  const raw = data || {};
  const catalogo = Array.isArray(raw.catalogo)
    ? (raw.catalogo as unknown[]).filter((item): item is RawRow => Boolean(item) && typeof item === "object").map(asRow).filter((row) => row.id)
    : [];
  const elegido = text(raw.elegido ?? raw.elegida);
  const chosen = catalogo.find((row) => row.id === elegido);
  return {
    estado: text(raw.estado) || "idle",
    instalado: Boolean(raw.instalado) || Boolean(chosen?.instalado),
    bytes: Number(raw.bytes || 0) || Number(chosen?.bytes || 0),
    recibidos: Number(raw.recibidos || 0),
    porcentaje: Number(raw.porcentaje || 0),
    orden: text(raw.orden),
    id: text(raw.id ?? raw.descargando),
    elegido,
    catalogo,
  };
}

export function emptyPiece(bytes = 0): LocalPiece {
  return { estado: "idle", instalado: false, bytes, recibidos: 0, porcentaje: 0, orden: "", id: "", elegido: "", catalogo: [] };
}

export function catalogSize(bytes: number) {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  if (bytes > 0) return `${Math.max(1, Math.round(bytes / 1000))} KB`;
  return "0 MB";
}

/** Grupo de tamaño para filtrar listas largas de modelos de texto. */
export type SizeBucket = "" | "small" | "mid" | "big";

export function sizeBucket(bytes: number): SizeBucket {
  if (bytes <= 3_000_000_000) return "small";
  if (bytes <= 8_000_000_000) return "mid";
  return "big";
}

export function sizeOptions(lang: Lang) {
  const t = STR[lang];
  return [
    { id: "", label: t.catSizeAll },
    { id: "small", label: t.catSizeSmall },
    { id: "mid", label: t.catSizeMid },
    { id: "big", label: t.catSizeBig },
  ];
}

function baseLang(code: string) {
  return code.trim().toLowerCase().split(/[-_]/)[0] || "";
}

export function langLabel(code: string, ui: Lang) {
  const base = baseLang(code);
  if (!base || base.length > 3) return code;
  try {
    const names = new Intl.DisplayNames([ui], { type: "language" });
    const shown = names.of(code.replace("_", "-")) || names.of(base);
    if (shown && shown.toLowerCase() !== code.toLowerCase()) return shown.charAt(0).toUpperCase() + shown.slice(1);
  } catch {
    // Sin Intl.DisplayNames: se muestra el código.
  }
  return code;
}

export type SelectRender = (props: {
  id: string;
  label: string;
  value: string;
  options: { id: string; label: string }[];
  onChange: (id: string) => void;
}) => ReactNode;

/** Fila en descarga: usa el estado propio del ítem o, si no viene, el estado general del catálogo. */
function rowState(piece: LocalPiece, row: CatalogRow) {
  if (row.estado) return { estado: row.estado, porcentaje: row.porcentaje, recibidos: row.recibidos, orden: row.orden };
  const owner = piece.id || piece.elegido;
  if ((piece.estado === "descargando" || piece.estado === "error") && owner === row.id) {
    return { estado: piece.estado, porcentaje: piece.porcentaje, recibidos: piece.recibidos, orden: piece.orden };
  }
  return { estado: row.instalado ? "listo" : "idle", porcentaje: 0, recibidos: 0, orden: "" };
}

export type CatalogAction = "descargar" | "cancelar" | "borrar" | "elegir";

/**
 * Lista de voces u oídos locales con filtros (idioma, tipo de voz), muestra, descarga por ítem
 * con progreso y borrado. Usa las clases de la tabla de modelos (ajustes) o de las tarjetas (inicio).
 */
export function LocalCatalog({
  kind,
  variant,
  lang,
  piece,
  name,
  act,
  select,
}: {
  kind: "voz" | "oido";
  variant: "settings" | "setup";
  lang: Lang;
  piece: LocalPiece;
  name: string;
  act: (action: CatalogAction, id: string) => Promise<void> | void;
  select: SelectRender;
}) {
  const t = STR[lang];
  const rows = piece.catalogo;
  const langs = useMemo(() => {
    const seen = new Map<string, string>();
    for (const row of rows) for (const code of row.idiomas) {
      const base = baseLang(code);
      if (base && !seen.has(base)) seen.set(base, langLabel(base, lang));
    }
    return [...seen.entries()].sort((a, b) => a[1].localeCompare(b[1]));
  }, [rows, lang]);
  const [langPick, setLangPick] = useState<string | null>(null);
  const shownLang = langPick ?? (langs.some(([code]) => code === lang) ? lang : "");
  const [gender, setGender] = useState<"" | "mujer" | "hombre">("");
  const [playing, setPlaying] = useState("");
  const [note, setNote] = useState("");
  const audioRef = useRef<HTMLAudioElement | null>(null);

  const visible = rows.filter((row) => {
    if (shownLang && row.idiomas.length && !row.idiomas.some((code) => baseLang(code) === shownLang || code === "*" || baseLang(code) === "multi")) return false;
    if (kind === "voz" && gender && row.genero && row.genero !== gender && row.genero !== "ambos") return false;
    return true;
  });

  async function preview(id: string) {
    setNote("");
    setPlaying(id);
    try {
      const response = await fetch("/api/local/voz/probar", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id, texto: fill(t.catPreviewText, { name }) }),
      });
      if (!response.ok) {
        const data = (await response.json().catch(() => ({}))) as { detail?: string };
        throw new Error(String(data.detail || t.catPreviewFail));
      }
      const type = response.headers.get("content-type") || "";
      if (type.startsWith("audio/")) {
        const blob = await response.blob();
        const url = URL.createObjectURL(blob);
        audioRef.current?.pause();
        const audio = new Audio(url);
        audioRef.current = audio;
        await new Promise<void>((resolve) => {
          audio.onended = () => resolve();
          audio.onerror = () => resolve();
          void audio.play().catch(() => resolve());
        });
        URL.revokeObjectURL(url);
      } else {
        const data = (await response.json().catch(() => ({}))) as { audio?: string; ms?: number };
        if (typeof data.audio === "string" && data.audio) {
          const audio = new Audio(data.audio.startsWith("data:") ? data.audio : `data:audio/wav;base64,${data.audio}`);
          audioRef.current = audio;
          await new Promise<void>((resolve) => {
            audio.onended = () => resolve();
            audio.onerror = () => resolve();
            void audio.play().catch(() => resolve());
          });
        } else if (Number(data.ms) > 0) {
          await new Promise((resolve) => window.setTimeout(resolve, Math.min(15000, Number(data.ms))));
        }
      }
    } catch (exc) {
      setNote(exc instanceof Error && exc.message ? exc.message : t.catPreviewFail);
    } finally {
      setPlaying("");
    }
  }

  const describe = (row: CatalogRow) => {
    const parts: string[] = [];
    if (row.idiomas.length) {
      const names = row.idiomas.map((code) => langLabel(code, lang));
      parts.push(kind === "oido" && names.length > 1 ? fill(t.catLangs, { list: names.join(", ") }) : names.join(", "));
    }
    if (kind === "voz" && row.genero) parts.push(row.genero === "hombre" ? t.voiceMan : row.genero === "mujer" ? t.voiceWoman : t.catBoth);
    if (row.motor) parts.push(row.motor);
    return parts.join(" · ");
  };

  const filters = (
    <>
      {langs.length > 1
        ? select({
            id: `${kind}-${variant}-lang`,
            label: t.catLang,
            value: shownLang,
            options: [{ id: "", label: t.catAll }, ...langs.map(([code, label]) => ({ id: code, label }))],
            onChange: (next) => setLangPick(next),
          })
        : null}
      {kind === "voz" && rows.some((row) => row.genero === "mujer") && rows.some((row) => row.genero === "hombre") ? (
        <div className="segmented catalog-gender" role="radiogroup" aria-label={t.voiceModel}>
          {(["", "mujer", "hombre"] as const).map((value) => (
            <button
              key={value || "all"}
              type="button"
              role="radio"
              aria-checked={gender === value}
              className={gender === value ? "on" : ""}
              onClick={() => setGender(value)}
            >
              {value === "mujer" ? t.voiceWoman : value === "hombre" ? t.voiceMan : t.catAllVoices}
            </button>
          ))}
        </div>
      ) : null}
    </>
  );

  const progress = (state: ReturnType<typeof rowState>, bytes: number) =>
    state.estado === "descargando" ? (
      <>
        <p className="model-progress-label">
          {fill(t.localProgress, {
            percent: String(Math.max(0, Math.min(100, Math.round(state.porcentaje)))),
            done: catalogSize(state.recibidos),
            total: catalogSize(bytes),
          })}
        </p>
        <div className="model-progress" role="progressbar" aria-valuenow={state.porcentaje} aria-valuemin={0} aria-valuemax={100}>
          <span style={{ width: `${state.porcentaje}%` }} />
        </div>
      </>
    ) : null;

  if (variant === "setup") {
    const btn = (extra = "") => `setup-mini${extra ? ` ${extra}` : ""}`;
    return (
      <div className="catalog setup-catalog">
        <div className="catalog-filters">{filters}</div>
        <div className="model-scroll">
          {visible.map((row) => {
            const state = rowState(piece, row);
            const chosen = row.id === piece.elegido;
            return (
              <article key={row.id} className={`setup-model${chosen && row.instalado ? " on" : ""}`}>
                <div className="setup-model-head">
                  <strong>
                    {row.nombre}
                    {row.recomendado ? <span className="model-reco">{t.localRecommended}</span> : null}
                  </strong>
                  <span>{catalogSize(row.bytes)}</span>
                </div>
                {describe(row) ? <p className="setup-note tight">{describe(row)}</p> : null}
                <div className="setup-model-actions">
                  {state.estado === "descargando" ? (
                    <button type="button" className={btn("danger")} disabled={state.orden === "cancelar"} onClick={() => void act("cancelar", row.id)}>{t.localCancel}</button>
                  ) : row.instalado ? (
                    <>
                      {chosen ? (
                        <span className="setup-ready-pill">{t.inUse}</span>
                      ) : (
                        <button type="button" className={btn("primary")} onClick={() => void act("elegir", row.id)}>{t.catUse}</button>
                      )}
                      {kind === "voz" ? (
                        <button type="button" className={btn()} disabled={Boolean(playing)} onClick={() => void preview(row.id)}>
                          {playing === row.id ? t.catPreviewing : t.catPreview}
                        </button>
                      ) : null}
                      <button type="button" className={btn("danger")} onClick={() => void act("borrar", row.id)}>{t.localDelete}</button>
                    </>
                  ) : (
                    <button type="button" className={btn("primary")} onClick={() => void act("descargar", row.id)}>{t.localDownload}</button>
                  )}
                </div>
                {progress(state, row.bytes)}
              </article>
            );
          })}
          {!visible.length ? <p className="setup-note tight">{t.catEmpty}</p> : null}
        </div>
        {note ? <p className="setup-warn">{note}</p> : null}
      </div>
    );
  }

  return (
    <div className="catalog">
      <div className="catalog-filters">{filters}</div>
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
            {visible.map((row) => {
              const state = rowState(piece, row);
              const chosen = row.id === piece.elegido;
              return (
                <Fragment key={row.id}>
                  <tr>
                    <td>
                      {row.instalado ? (
                        <label className="intel-check">
                          <input
                            type="checkbox"
                            checked={chosen}
                            aria-label={row.nombre}
                            onChange={() => {
                              if (!chosen) void act("elegir", row.id);
                            }}
                          />
                          <strong>{row.nombre}</strong>
                        </label>
                      ) : (
                        <strong>{row.nombre}</strong>
                      )}
                      {row.recomendado ? <span className="model-reco">{t.localRecommended}</span> : null}
                      {describe(row) ? <p className="settings-note catalog-sub">{describe(row)}</p> : null}
                      {state.estado === "error" ? <p className="settings-note error">{kind === "voz" ? t.speakFail : t.earFail}</p> : null}
                    </td>
                    <td className="model-size">{catalogSize(row.bytes)}</td>
                    <td>
                      <div className="model-actions">
                        {state.estado === "descargando" ? (
                          <button type="button" className="upd-btn danger" disabled={state.orden === "cancelar"} onClick={() => void act("cancelar", row.id)}>
                            {state.orden === "cancelar" ? t.localCanceling : t.localCancel}
                          </button>
                        ) : row.instalado ? (
                          <>
                            {kind === "voz" ? (
                              <button type="button" className="upd-btn ghost" disabled={Boolean(playing)} onClick={() => void preview(row.id)}>
                                {playing === row.id ? t.catPreviewing : t.catPreview}
                              </button>
                            ) : null}
                            <button type="button" className="upd-btn danger" onClick={() => void act("borrar", row.id)}>
                              {t.localDelete}
                            </button>
                          </>
                        ) : (
                          <button type="button" className="upd-btn primary" onClick={() => void act("descargar", row.id)}>
                            {t.localDownload}
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                  {state.estado === "descargando" ? (
                    <tr>
                      <td colSpan={3}>{progress(state, row.bytes)}</td>
                    </tr>
                  ) : null}
                </Fragment>
              );
            })}
            {!visible.length ? (
              <tr>
                <td colSpan={3}>
                  <p className="settings-note">{t.catEmpty}</p>
                </td>
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
      {note ? <p className="settings-note error">{note}</p> : null}
    </div>
  );
}
