import { useReducedMotion } from "framer-motion";
import { Suspense, lazy, useEffect, useRef, useState, type MutableRefObject, type RefObject } from "react";
import type { MascotId } from "./mascots";
import type { OrbState } from "./orbe/OrbEngine";

const NovaOrb = lazy(() => import("./orbe/NovaOrb"));

export type Mood = "idle" | "thinking" | "working" | "speaking" | "listening";
export type Pose = "idle" | "sleepy" | "alert" | "transcribing" | "thinking" | "writing" | "working" | "talking";

export type Play = "rest" | "ball" | "wander" | "dance" | "stretch" | "look" | "knock";

export const ACTIVITIES: { id: Exclude<Play, "rest"> | "nap"; ms: number }[] = [
  { id: "ball", ms: 9600 },
  { id: "wander", ms: 9000 },
  { id: "dance", ms: 6000 },
  { id: "stretch", ms: 4200 },
  { id: "look", ms: 6000 },
  { id: "nap", ms: 14000 },
];

type Look = { x: number; y: number };

export type VoiceLevel = { who: string; bars: number[] };
/** Volumen de la frase que suena por los altavoces: `levels[i]` cubre `step` segundos desde `start` (performance.now). */
export type SpeechMouth = { clip: number; levels: number[]; step: number; start: number };

const MOUTH_Y: Partial<Record<MascotId, number>> = { luna: 174, dino: 150, panter: 145 };

/** Abre la boca y mueve las ondas con la voz de la IA; si no llega audio, imita sílabas. */
function useTalkLevel(
  target: RefObject<HTMLElement | null>,
  on: boolean,
  kind: MascotId,
  voice?: MutableRefObject<VoiceLevel>,
  speech?: MutableRefObject<SpeechMouth>,
) {
  useEffect(() => {
    const el = target.current;
    if (!el) return;
    if (!on) {
      el.style.removeProperty("--talk");
      return;
    }
    let frame = 0;
    let level = 0;
    let mean = 0.7;
    let syllable = 0;
    let nextSyllable = 0;
    const tick = (now: number) => {
      const live = voice?.current;
      const clip = speech?.current;
      const index = clip && clip.levels.length ? Math.floor((now - clip.start) / (clip.step * 1000)) : -1;
      let goal: number;
      let loud = -1;
      if (live && live.who === "ia" && live.bars.length) {
        loud = live.bars.reduce((sum, value) => sum + value, 0) / live.bars.length;
      } else if (clip && index >= 0 && index < clip.levels.length) {
        loud = clip.levels[index];
      }
      if (loud >= 0) {
        // La voz casi nunca baja a cero dentro de una frase: la boca sigue las subidas y
        // bajadas de cada sílaba respecto al volumen reciente, no el volumen absoluto.
        mean += (loud - mean) * 0.05;
        goal = loud < 0.06 ? 0 : Math.min(1, Math.max(0, (loud - mean * 0.75) / (mean * 0.55 + 0.04)));
      } else {
        if (now >= nextSyllable) {
          syllable = Math.random() < 0.3 ? 0 : 0.5 + Math.random() * 0.5;
          nextSyllable = now + 90 + Math.random() * 140;
        }
        goal = syllable;
      }
      level += (goal - level) * (goal > level ? 0.55 : 0.35);
      el.style.setProperty("--talk", level.toFixed(3));
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(frame);
      el.style.removeProperty("--talk");
    };
  }, [target, on, kind, voice, speech]);
}

function TalkWaves({ y }: { y: number }) {
  return (
    <g className="x-talk-waves" aria-hidden="true">
      {[0, 1, 2].map((index) => (
        <g key={index} className="x-talk-ring" style={{ animationDelay: `${index * 0.38}s` }}>
          <path d={`M206 ${y - 22} Q222 ${y} 206 ${y + 22}`} />
          <path d={`M34 ${y - 22} Q18 ${y} 34 ${y + 22}`} />
        </g>
      ))}
    </g>
  );
}

function clamp(value: number, limit: number) {
  return Math.max(-limit, Math.min(limit, value));
}

export function Dust({ count = 34, spread = 0.46 }: { count?: number; spread?: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const reduced = useReducedMotion();

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const specks = Array.from({ length: count }, () => ({
      x: 0.5 + (Math.random() - 0.5) * spread,
      y: 0.46 + (Math.random() - 0.5) * 0.62,
      r: Math.random() * 3.2 + 1.1,
      speed: Math.random() * 0.00028 + 0.00012,
      sway: Math.random() * 0.018 + 0.006,
      phase: Math.random() * Math.PI * 2,
      alpha: Math.random() * 0.42 + 0.18,
    }));
    let frame = 0;
    let tick = 0;
    let tint = "126, 214, 160";

    const draw = () => {
      if (tick++ % 30 === 0) {
        tint = getComputedStyle(document.documentElement).getPropertyValue("--accent-rgb").trim() || tint;
      }
      const rect = canvas.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      const width = Math.max(1, Math.floor(rect.width));
      const height = Math.max(1, Math.floor(rect.height));
      if (canvas.width !== Math.floor(width * dpr) || canvas.height !== Math.floor(height * dpr)) {
        canvas.width = Math.floor(width * dpr);
        canvas.height = Math.floor(height * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, height);
      const now = performance.now() / 1000;
      for (const speck of specks) {
        if (!reduced) {
          speck.y -= speck.speed;
          if (speck.y < 0.12) {
            speck.y = 0.78;
            speck.x = 0.5 + (Math.random() - 0.5) * spread;
          }
        }
        const x = (speck.x + Math.sin(now * 0.7 + speck.phase) * speck.sway) * width;
        const y = speck.y * height;
        const glow = ctx.createRadialGradient(x, y, 0, x, y, speck.r * 4.2);
        glow.addColorStop(0, `rgba(${tint}, ${speck.alpha})`);
        glow.addColorStop(0.45, `rgba(${tint}, ${speck.alpha * 0.35})`);
        glow.addColorStop(1, `rgba(${tint}, 0)`);
        ctx.fillStyle = glow;
        ctx.beginPath();
        ctx.arc(x, y, speck.r * 4.2, 0, Math.PI * 2);
        ctx.fill();
      }
      frame = requestAnimationFrame(draw);
    };

    frame = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(frame);
  }, [count, reduced, spread]);

  return <canvas ref={ref} className="dust" aria-hidden="true" />;
}

const ORB_STATE: Record<Pose, OrbState> = {
  idle: "idle",
  sleepy: "idle",
  alert: "listening",
  transcribing: "listening",
  thinking: "thinking",
  writing: "working",
  working: "working",
  talking: "talking",
};

const GAZE: Partial<Record<Pose, Look>> = {
  thinking: { x: 3, y: -4 },
  transcribing: { x: 3.5, y: -1.5 },
  talking: { x: 0, y: 1 },
  writing: { x: 3, y: 4 },
  working: { x: 0, y: 2.5 },
  alert: { x: 0, y: 0 },
};

const DINO_SPIKES: [number, number, number, number][] = [
  [146, 62, -70, 0.85],
  [178, 80, -40, 1],
  [195, 110, -10, 1],
  [190, 142, 20, 0.9],
  [170, 178, 10, 0.75],
];

const DINO_TAIL_SPIKES: [number, number, number, number][] = [
  [178, 196, -92, 0.78],
  [200, 196.5, -80, 0.68],
  [219, 201, -60, 0.56],
];

function Spike({ x, y, deg, size }: { x: number; y: number; deg: number; size: number }) {
  return (
    <path
      d="M-15 9 C-15 -6 -8 -22 0 -22 C8 -22 15 -6 15 9 Z"
      fill="url(#di-spike)"
      transform={`translate(${x} ${y}) rotate(${deg + 90}) scale(${size})`}
    />
  );
}

function CrestPlate({
  x,
  y,
  deg,
  size,
  fill = "url(#di-spike)",
}: {
  x: number;
  y: number;
  deg: number;
  size: number;
  fill?: string;
}) {
  return (
    <path
      d="M-16 14 C-18 2 -12 -16 -6 -26 C-2 -31 2 -31 6 -26 C12 -16 18 2 16 14 C8 18 -8 18 -16 14 Z"
      fill={fill}
      transform={`translate(${x} ${y}) rotate(${deg}) scale(${size})`}
    />
  );
}

export function Mascot({
  pose,
  kind = "luna",
  play = "rest",
  onPoke,
  label,
  compact = false,
  core = false,
  stage = false,
  voice,
  speech,
}: {
  pose: Pose;
  kind?: MascotId;
  play?: Play;
  onPoke?: () => void;
  label?: string;
  compact?: boolean;
  core?: boolean;
  stage?: boolean;
  voice?: MutableRefObject<VoiceLevel>;
  speech?: MutableRefObject<SpeechMouth>;
}) {
  const [poked, setPoked] = useState(0);
  const dino = kind === "dino";
  const panter = kind === "panter";
  const anchor = useRef<HTMLDivElement>(null);
  const reduced = useReducedMotion();
  const [look, setLook] = useState<Look>({ x: 0, y: 0 });
  const [blink, setBlink] = useState(false);

  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      const el = anchor.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const dx = (event.clientX - (rect.left + rect.width / 2)) / window.innerWidth;
      const dy = (event.clientY - (rect.top + rect.height / 2)) / window.innerHeight;
      setLook({ x: clamp(dx * 16, 4), y: clamp(dy * 12, 3) });
    };
    window.addEventListener("pointermove", onMove);
    return () => window.removeEventListener("pointermove", onMove);
  }, []);

  useEffect(() => {
    if (reduced) return;
    let timer = 0;
    let close = 0;
    const loop = () => {
      timer = window.setTimeout(() => {
        setBlink(true);
        close = window.setTimeout(() => setBlink(false), 140);
        loop();
      }, 2200 + Math.random() * 3000);
    };
    loop();
    return () => {
      window.clearTimeout(timer);
      window.clearTimeout(close);
    };
  }, [reduced]);

  const gaze = GAZE[pose] ?? look;
  const speaking = stage && pose === "talking" && kind !== "atlas";
  useTalkLevel(anchor, speaking, kind, voice, speech);

  return (
    <div
      className="mascot"
      ref={anchor}
      data-play={play}
      data-kind={kind}
      data-speaking={speaking ? "on" : undefined}
      aria-hidden={onPoke ? undefined : true}
      role={onPoke ? "button" : undefined}
      tabIndex={onPoke ? 0 : undefined}
      aria-label={onPoke ? label : undefined}
      onPointerDown={
        onPoke
          ? (event) => {
              event.stopPropagation();
              setPoked((value) => value + 1);
              onPoke();
            }
          : undefined
      }
      onKeyDown={
        onPoke
          ? (event) => {
              if (event.key !== "Enter" && event.key !== " ") return;
              event.preventDefault();
              onPoke();
            }
          : undefined
      }
    >
      {kind === "atlas" ? (
        <Suspense fallback={<div className="nova-orb" />}>
          <NovaOrb state={ORB_STATE[pose]} compact={compact} core={core} pulse={poked + (play === "rest" ? 0 : 1000)} />
        </Suspense>
      ) : (
      <svg className="lu" viewBox="0 0 240 260" data-pose={pose} data-kind={kind}>
        <defs>
          <radialGradient id="lu-skin" cx="40%" cy="32%" r="78%">
            <stop offset="0" stopColor="#ffffff" />
            <stop offset="0.55" stopColor="#e4e8f4" />
            <stop offset="1" stopColor="#aab4d4" />
          </radialGradient>
          <radialGradient id="di-skin" cx="40%" cy="30%" r="80%">
            <stop offset="0" stopColor="#dcf5d6" />
            <stop offset="0.55" stopColor="#abdea7" />
            <stop offset="1" stopColor="#86c88b" />
          </radialGradient>
          <radialGradient id="di-spike" cx="40%" cy="30%" r="80%">
            <stop offset="0" stopColor="#ffd59a" />
            <stop offset="1" stopColor="#ef8f35" />
          </radialGradient>
          <radialGradient id="di-crest" cx="42%" cy="24%" r="78%">
            <stop offset="0" stopColor="#fff6d4" />
            <stop offset="0.45" stopColor="#ffc56a" />
            <stop offset="1" stopColor="#ef8a2e" />
          </radialGradient>
          <radialGradient id="lu-moon" cx="35%" cy="35%" r="70%">
            <stop offset="0" stopColor="#fffbe8" />
            <stop offset="1" stopColor="#ffc96a" />
          </radialGradient>
          <radialGradient id="pa-skin" cx="38%" cy="28%" r="82%">
            <stop offset="0" stopColor="#3d3744" />
            <stop offset="0.6" stopColor="#25212b" />
            <stop offset="1" stopColor="#17141b" />
          </radialGradient>
          <mask id="pa-crescent" maskUnits="userSpaceOnUse" x="104" y="176" width="32" height="32">
            <rect x="104" y="176" width="32" height="32" fill="#fff" />
            <circle cx="126" cy="187" r="8.5" fill="#000" />
          </mask>
          <mask id="lu-crescent" maskUnits="userSpaceOnUse" x="96" y="8" width="48" height="48">
            <rect x="96" y="8" width="48" height="48" fill="#fff" />
            <circle cx="127" cy="27" r="11" fill="#000" />
          </mask>
        </defs>

        {pose === "alert" && (
          <g>
            <Spark x={36} y={98} />
            <Spark x={206} y={92} delay="0.3s" />
            <Spark x={62} y={44} delay="0.6s" small />
            <Spark x={182} y={30} delay="0.9s" small />
          </g>
        )}

        <ellipse className="lu-shadow" cx="120" cy="244" rx="60" ry="8" />

        <g className="lu-bob">
          {dino ? (
            <g className="lu-squish">
              <DinoBody pose={pose} blink={blink} gaze={gaze} front={play === "knock"} />
            </g>
          ) : panter ? (
            <g className="lu-squish">
              <PanterBody pose={pose} blink={blink} gaze={gaze} front={play === "knock"} />
            </g>
          ) : (
          <g className="lu-squish">
            <ellipse className="lu-halo back" cx="120" cy="50" rx="30" ry="7" />
            <g className="lu-antenna">
              <path className="lu-stem" d="M120 68 Q112 56 120 44" />
              <g className="lu-moon">
                <circle className="lu-moon-glow" cx="120" cy="32" r="18" />
                <circle cx="120" cy="32" r="13" fill="url(#lu-moon)" mask="url(#lu-crescent)" />
              </g>
            </g>
            <ellipse className="lu-foot lu-line" cx="94" cy="219" rx="17" ry="10" />
            <ellipse className="lu-foot lu-line" cx="146" cy="219" rx="17" ry="10" />
            <path
              className="lu-line lu-body"
              d="M120 64 C171 64 197 104 197 150 C197 198 164 222 120 222 C76 222 43 198 43 150 C43 104 69 64 120 64 Z"
              fill="url(#lu-skin)"
            />
            <g className="lu-craters">
              <path className="lu-mare" d="M58 112 C64 96 82 92 90 102 C96 110 86 120 74 122 C64 124 56 120 58 112 Z" />
              <path className="lu-mare" d="M150 196 C160 186 178 186 182 194 C184 202 170 210 158 208 C150 206 146 202 150 196 Z" />
              <Crater x={162} y={98} r={9} />
              <Crater x={182} y={132} r={6} />
              <Crater x={64} y={188} r={7} />
              <Crater x={98} y={204} r={5} />
              <Crater x={140} y={80} r={4.5} />
              <Crater x={186} y={168} r={4} />
            </g>
            <ellipse className="lu-gloss" cx="92" cy="96" rx="20" ry="10" transform="rotate(-24 92 96)" />
            <ellipse className="lu-cheek" cx="80" cy="166" rx="12" ry="7" />
            <ellipse className="lu-cheek" cx="160" cy="166" rx="12" ry="7" />
            {pose === "sleepy" ? (
              <g className="lu-sleep-eyes">
                <path d="M86 144 Q98 153 110 144" />
                <path d="M130 144 Q142 153 154 144" />
              </g>
            ) : (
              <g className={blink ? "lu-eyes blink" : "lu-eyes"}>
                <Eye x={98} y={142} gaze={gaze} />
                <Eye x={142} y={142} gaze={gaze} />
              </g>
            )}
            {pose === "idle" ? (
              <g>
                <path className="lu-mouth-fill" d="M109 168 Q120 186 131 168 Z" />
                <ellipse cx="120" cy="177" rx="5.5" ry="3.2" fill="#ff8f9c" />
              </g>
            ) : (
              <Mouth pose={pose} />
            )}
            <ellipse className="lu-arm left lu-line" cx="56" cy="170" rx="10" ry="15" />
            <ellipse className="lu-arm right lu-line" cx="184" cy="170" rx="10" ry="15" />
            <path className="lu-halo front" d="M90 50 A30 7 0 0 0 150 50" />
          </g>
          )}
        </g>

        {play === "ball" && (
          <g className="x-ball-x">
            <g className="x-ball-y">
              <g className="x-ball-spin">
                <circle cx="16" cy="230" r="15" fill="var(--copper)" />
                <path d="M16 215 A15 15 0 0 1 31 230 L16 230 Z" fill="#fff" opacity="0.9" />
                <path d="M16 245 A15 15 0 0 1 1 230 L16 230 Z" fill="#fff" opacity="0.9" />
                <circle cx="16" cy="230" r="15" fill="none" stroke="rgba(0, 0, 0, 0.25)" strokeWidth="1.5" />
                <circle cx="16" cy="230" r="3" fill="#fff" />
                <ellipse cx="10" cy="223" rx="4" ry="2.4" fill="#fff" opacity="0.6" transform="rotate(-30 10 223)" />
              </g>
            </g>
          </g>
        )}

        {speaking ? <TalkWaves y={(MOUTH_Y[kind] ?? 150) - 22} /> : null}

        {pose === "talking" && !speaking && (
          <g className="x-waves">
            {[0, 1, 2].map((index) => (
              <g key={index} style={{ animationDelay: `${index * 0.3}s` }} className="x-wave">
                <path d={`M${208 + index * 9} ${122 - index * 6} Q${218 + index * 11} ${140} ${208 + index * 9} ${158 + index * 6}`} />
                <path d={`M${32 - index * 9} ${122 - index * 6} Q${22 - index * 11} ${140} ${32 - index * 9} ${158 + index * 6}`} />
              </g>
            ))}
          </g>
        )}

        {play === "dance" && (
          <g className="x-notes">
            <text x="30" y="90" className="n1">♪</text>
            <text x="196" y="70" className="n2">♫</text>
            <text x="44" y="50" className="n3">♪</text>
          </g>
        )}

        {pose === "sleepy" && (
          <g className="x-zzz">
            <text x="160" y="94" className="z1">z</text>
            <text x="174" y="74" className="z2">z</text>
            <text x="190" y="52" className="z3">Z</text>
          </g>
        )}

        {pose === "thinking" && (
          <g>
            <circle className="x-bubble" cx="168" cy="98" r="4" />
            <circle className="x-bubble b2" cx="180" cy="82" r="6.5" />
            <g className="x-cloud">
              <circle cx="198" cy="58" r="13" />
              <circle cx="213" cy="52" r="14" />
              <circle cx="226" cy="61" r="10" />
              <circle cx="205" cy="67" r="11" />
              <circle cx="220" cy="69" r="10" />
            </g>
            <circle className="x-dot" cx="202" cy="61" r="2.6" />
            <circle className="x-dot d2" cx="212" cy="61" r="2.6" />
            <circle className="x-dot d3" cx="222" cy="61" r="2.6" />
          </g>
        )}

        {pose === "transcribing" && (
          <g>
            {[0, 1, 2, 3, 4].map((index) => (
              <rect
                key={index}
                className="x-bar"
                x={204 + index * 7}
                y="104"
                width="4"
                height="30"
                rx="2"
                style={{ animationDelay: `${index * 0.12}s` }}
              />
            ))}
          </g>
        )}

        {pose === "writing" && (
          <g transform="translate(150 182) rotate(-8)">
            <rect className="x-pad" x="0" y="0" width="56" height="42" rx="6" />
            <path className="x-ink l1" d="M9 12 H47" />
            <path className="x-ink l2" d="M9 21 H47" />
            <path className="x-ink l3" d="M9 30 H35" />
            <g className="x-pencil">
              <g transform="translate(42 2) rotate(35)">
                <rect x="-3" y="-24" width="6" height="20" rx="1" fill="#ffcf5a" />
                <rect x="-3" y="-27" width="6" height="4" rx="1" fill="#ff9488" />
                <path d="M-3 -4 L3 -4 L0 4 Z" fill="#f3d9b0" />
                <path d="M-1 1.6 L1 1.6 L0 4 Z" fill="#4a3324" />
              </g>
            </g>
          </g>
        )}

        {pose === "working" && (
          <g>
            <g className="x-gear">
              <circle className="x-teeth" cx="50" cy="76" r="12" />
              <circle className="x-gear-body" cx="50" cy="76" r="9" />
              <circle className="x-gear-hole" cx="50" cy="76" r="3.5" />
            </g>
            <g className="x-gear small">
              <circle className="x-teeth small" cx="30" cy="56" r="7" />
              <circle className="x-gear-body" cx="30" cy="56" r="5" />
              <circle className="x-gear-hole" cx="30" cy="56" r="2" />
            </g>
          </g>
        )}
      </svg>
      )}
    </div>
  );
}

function DinoBody({ pose, blink, gaze, front = false }: { pose: Pose; blink: boolean; gaze: Look; front?: boolean }) {
  const rightArm = <ellipse className="lu-arm right di-line" cx="164" cy="198" rx="10" ry="16" />;
  return (
    <>
      <g className="di-tail">
        <g className="di-spikes">
          {DINO_TAIL_SPIKES.map(([x, y, deg, size], index) => (
            <Spike key={index} x={x} y={y} deg={deg} size={size} />
          ))}
        </g>
        <path className="di-line" d="M150 198 C182 192 212 192 234 204 C228 220 192 232 150 230 Z" fill="url(#di-skin)" />
        <path d="M160 222 C190 224 214 218 228 210" fill="none" stroke="#f3e4b8" strokeWidth="5" strokeLinecap="round" opacity="0.8" />
      </g>
      <g className="di-spikes">
        {DINO_SPIKES.map(([x, y, deg, size], index) => (
          <Spike key={index} x={x} y={y} deg={deg} size={size} />
        ))}
      </g>
      <g className="di-crest">
        <CrestPlate x={96} y={64} deg={-24} size={0.78} />
        <CrestPlate x={110} y={58} deg={-11} size={0.98} />
        <CrestPlate x={120} y={55} deg={0} size={1.08} fill="url(#di-crest)" />
        <CrestPlate x={130} y={58} deg={11} size={0.98} />
        <CrestPlate x={144} y={64} deg={24} size={0.78} />
      </g>
      <path className="di-line" d="M70 164 C56 204 72 240 118 240 C164 240 180 204 166 164 Z" fill="url(#di-skin)" />
      <ellipse className="di-belly" cx="118" cy="208" rx="33" ry="27" />
      <ellipse className="lu-foot di-line" cx="90" cy="236" rx="20" ry="12" />
      <ellipse className="lu-foot di-line" cx="146" cy="236" rx="20" ry="12" />
      {[80, 89, 98, 136, 145, 154].map((x) => (
        <ellipse key={x} className="di-toe" cx={x} cy="243" rx="3.4" ry="2.6" />
      ))}
      <ellipse className="lu-arm left di-line" cx="72" cy="198" rx="10" ry="16" />
      {front ? null : rightArm}
      <path
        className="di-line"
        d="M120 56 C168 56 199 86 199 121 C199 158 168 182 120 182 C72 182 41 158 41 121 C41 86 72 56 120 56 Z"
        fill="url(#di-skin)"
      />
      <ellipse className="lu-gloss" cx="88" cy="80" rx="22" ry="9" transform="rotate(-20 88 80)" />
      <ellipse className="lu-cheek" cx="72" cy="148" rx="13" ry="8" />
      <ellipse className="lu-cheek" cx="168" cy="148" rx="13" ry="8" />
      {pose === "sleepy" ? (
        <g className="lu-sleep-eyes">
          <path d="M80 126 Q94 136 108 126" />
          <path d="M132 126 Q146 136 160 126" />
        </g>
      ) : (
        <g className={blink ? "lu-eyes blink" : "lu-eyes"}>
          <Eye x={94} y={124} gaze={gaze} dino />
          <Eye x={146} y={124} gaze={gaze} dino />
        </g>
      )}
      {pose === "idle" ? (
        <g>
          <path d="M108 146 Q120 166 132 146 Z" className="lu-mouth-fill" />
          <ellipse cx="120" cy="155" rx="6" ry="3.5" fill="#ff8f86" />
        </g>
      ) : (
        <g transform="translate(0 -24)">
          <Mouth pose={pose} />
        </g>
      )}
      {front ? rightArm : null}
    </>
  );
}

function PanterBody({ pose, blink, gaze, front = false }: { pose: Pose; blink: boolean; gaze: Look; front?: boolean }) {
  const rightArm = <ellipse className="lu-arm right pa-line" cx="136" cy="208" rx="11" ry="24" />;
  return (
    <>
      <g className="pa-tail">
        <path className="pa-tail-rim" d="M156 228 C198 232 216 200 208 172 C204 158 194 152 198 140" />
        <path className="pa-tail-fur" d="M156 228 C198 232 216 200 208 172 C204 158 194 152 198 140" />
      </g>
      <g className="pa-ear left">
        <circle className="pa-line" cx="64" cy="68" r="25" fill="url(#pa-skin)" />
        <circle cx="67" cy="71" r="14.5" fill="#f2a0ae" />
      </g>
      <g className="pa-ear right">
        <circle className="pa-line" cx="176" cy="68" r="25" fill="url(#pa-skin)" />
        <circle cx="173" cy="71" r="14.5" fill="#f2a0ae" />
      </g>
      <path className="pa-line" d="M76 166 C62 204 70 238 120 239 C170 238 178 204 164 166 Z" fill="url(#pa-skin)" />
      <ellipse className="pa-line" cx="80" cy="222" rx="20" ry="17" fill="url(#pa-skin)" />
      <ellipse className="pa-line" cx="160" cy="222" rx="20" ry="17" fill="url(#pa-skin)" />
      <ellipse className="lu-arm left pa-line" cx="104" cy="208" rx="11" ry="24" />
      {front ? null : rightArm}
      <ellipse className="lu-foot pa-line" cx="102" cy="236" rx="14" ry="9" />
      <ellipse className="lu-foot pa-line" cx="138" cy="236" rx="14" ry="9" />
      {[98, 106, 134, 142].map((x) => (
        <path key={x} className="pa-toe" d={`M${x} 232 V240`} />
      ))}
      <path
        className="pa-line"
        d="M120 52 C171 52 199 84 199 117 C199 151 172 172 120 172 C68 172 41 151 41 117 C41 84 69 52 120 52 Z"
        fill="url(#pa-skin)"
      />
      <path className="pa-tuft" d="M110 54 Q116 44 120 53 Q125 43 131 54" />
      <ellipse className="lu-gloss pa-gloss" cx="86" cy="76" rx="22" ry="9" transform="rotate(-20 86 76)" />
      <path className="pa-brow" d="M86 93 Q94 89.5 101 92.5" />
      <path className="pa-brow" d="M139 92.5 Q146 89.5 154 93" />
      <ellipse className="lu-cheek" cx="70" cy="139" rx="14" ry="8.5" />
      <ellipse className="lu-cheek" cx="170" cy="139" rx="14" ry="8.5" />
      {pose === "sleepy" ? (
        <g className="lu-sleep-eyes">
          <path d="M80 118 Q94 128 108 118" />
          <path d="M132 118 Q146 128 160 118" />
        </g>
      ) : (
        <g className={blink ? "lu-eyes blink" : "lu-eyes"}>
          <Eye x={94} y={116} gaze={gaze} variant="cat" />
          <Eye x={146} y={116} gaze={gaze} variant="cat" />
        </g>
      )}
      <path d="M114 131 Q120 128 126 131 Q124 137 120 138 Q116 137 114 131 Z" fill="#f08a9c" />
      {pose === "idle" ? (
        <g>
          <path d="M114 142.5 Q117 149.5 120 142.5 Q123 149.5 126 142.5 Q123 152 120 146 Q117 152 114 142.5 Z" fill="#c45472" opacity="0.55" />
          <path className="lu-mouth" d="M113 141.5 Q116.5 148 120 142 Q123.5 148 127 141.5" />
        </g>
      ) : (
        <g transform="translate(0 -29)">
          <Mouth pose={pose} />
        </g>
      )}
      <path className="pa-collar" d="M78 160 Q120 180 162 160 L163 169 Q120 190 77 169 Z" />
      <g className="pa-charm">
        <circle cx="120" cy="180" r="3" fill="none" stroke="#f4c75a" strokeWidth="2" />
        <circle cx="120" cy="192" r="10" fill="url(#lu-moon)" mask="url(#pa-crescent)" />
      </g>
      {front ? rightArm : null}
    </>
  );
}

function Eye({
  x,
  y,
  gaze,
  dino = false,
  variant,
}: {
  x: number;
  y: number;
  gaze: Look;
  dino?: boolean;
  variant?: "cat";
}) {
  if (variant === "cat") {
    return (
      <g className="lu-eye">
        <g className="lu-look" style={{ transform: `translate(${gaze.x}px, ${gaze.y}px)` }}>
          <ellipse cx={x} cy={y + 1} rx="16.5" ry="18" fill="#2a1406" stroke="#f1dcc4" strokeWidth="1.8" strokeOpacity="0.55" />
          <ellipse cx={x} cy={y + 8} rx="12" ry="8.5" fill="#c98422" opacity="0.85" />
          <ellipse cx={x} cy={y + 10} rx="7" ry="4.5" fill="#f5c35a" opacity="0.7" />
          <circle cx={x + 5.5} cy={y - 5.5} r="6.2" fill="#fff" />
          <circle cx={x - 5.5} cy={y + 6} r="2.8" fill="#fff" opacity="0.9" />
          <circle cx={x + 7} cy={y + 9} r="1.4" fill="#fff" opacity="0.7" />
        </g>
      </g>
    );
  }
  if (dino) {
    return (
      <g className="lu-eye">
        <g className="lu-look" style={{ transform: `translate(${gaze.x}px, ${gaze.y}px)` }}>
          <ellipse cx={x} cy={y} rx="15" ry="17" fill="#2a1408" />
          <ellipse cx={x} cy={y + 7} rx="10" ry="7" fill="#b8641f" opacity="0.75" />
          <circle cx={x + 5} cy={y - 6} r="5.4" fill="#fff" />
          <circle cx={x - 5} cy={y + 6} r="2.4" fill="#fff" opacity="0.8" />
        </g>
      </g>
    );
  }
  return (
    <g className="lu-eye">
      <g className="lu-look" style={{ transform: `translate(${gaze.x}px, ${gaze.y}px)` }}>
        <ellipse cx={x} cy={y} rx="14" ry="16" fill="#141b44" />
        <ellipse cx={x} cy={y + 7} rx="9.5" ry="6.5" fill="#3d56a8" opacity="0.75" />
        <circle cx={x + 5} cy={y - 6} r="5.6" fill="#fff" />
        <circle cx={x - 5} cy={y + 6} r="2.6" fill="#fff" opacity="0.85" />
      </g>
    </g>
  );
}

function Mouth({ pose }: { pose: Pose }) {
  if (pose === "alert") {
    return (
      <g>
        <ellipse className="lu-mouth-fill" cx="120" cy="173" rx="7" ry="8" />
        <ellipse cx="120" cy="177" rx="4" ry="3" fill="#ff8f86" />
      </g>
    );
  }
  if (pose === "talking") {
    return (
      <g className="lu-speak">
        <ellipse className="lu-mouth-fill" cx="120" cy="174" rx="9" ry="8" />
        <ellipse cx="120" cy="178.5" rx="5.5" ry="3" fill="#ff8f9c" />
      </g>
    );
  }
  if (pose === "writing") return <ellipse className="lu-mouth-fill lu-talk" cx="120" cy="172" rx="7" ry="5" />;
  if (pose === "sleepy") return <ellipse className="lu-mouth-fill" cx="120" cy="173" rx="4" ry="3.2" />;
  if (pose === "thinking") return <path className="lu-mouth" d="M111 173 Q115.5 168 120 173 T129 173" />;
  if (pose === "transcribing" || pose === "working") return <path className="lu-mouth" d="M113 172 Q120 175 127 172" />;
  return <path className="lu-mouth" d="M111 169 Q120 179 129 169" />;
}

function Crater({ x, y, r }: { x: number; y: number; r: number }) {
  return (
    <g>
      <circle cx={x} cy={y} r={r} className="lu-crater" />
      <path className="lu-crater-rim" d={`M${x - r * 0.8} ${y + r * 0.55} A${r} ${r} 0 0 0 ${x + r * 0.8} ${y + r * 0.55}`} />
    </g>
  );
}

function Spark({ x, y, delay = "0s", small = false }: { x: number; y: number; delay?: string; small?: boolean }) {
  const size = small ? 5 : 8;
  const d = `M${x} ${y - size} Q${x + 1.5} ${y - 1.5} ${x + size} ${y} Q${x + 1.5} ${y + 1.5} ${x} ${y + size} Q${x - 1.5} ${y + 1.5} ${x - size} ${y} Q${x - 1.5} ${y - 1.5} ${x} ${y - size} Z`;
  return <path className="x-spark" d={d} style={{ animationDelay: delay }} />;
}
