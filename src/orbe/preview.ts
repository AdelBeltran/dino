import { OrbEngine, type OrbState } from "./OrbEngine";

const LABELS: Record<OrbState, string> = {
  idle: "En reposo",
  listening: "Te estoy escuchando…",
  talking: "Hablando",
  thinking: "Pensando…",
  working: "Trabajando en tu tarea",
};

const big = new OrbEngine(document.getElementById("orb")!);
const mini = new OrbEngine(document.getElementById("mini")!, { compact: true });
const status = document.getElementById("status")!;
const miniLine = document.getElementById("mini-line")!;
const micButton = document.getElementById("mic") as HTMLButtonElement;

let state: OrbState = "idle";
let analyser: AnalyserNode | null = null;
const samples = new Uint8Array(1024);

function pick(next: OrbState) {
  state = next;
  big.setState(next);
  mini.setState(next);
  status.textContent = LABELS[next];
  miniLine.textContent = next === "idle" ? "Di «Atlas» para llamarme" : LABELS[next];
  document.querySelectorAll<HTMLButtonElement>("[data-state]").forEach((button) => {
    button.classList.toggle("on", button.dataset.state === next);
  });
}

document.querySelectorAll<HTMLButtonElement>("[data-state]").forEach((button) => {
  button.addEventListener("click", () => pick(button.dataset.state as OrbState));
});

micButton.addEventListener("click", async () => {
  if (analyser) return;
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    const context = new AudioContext();
    analyser = context.createAnalyser();
    analyser.fftSize = 1024;
    context.createMediaStreamSource(stream).connect(analyser);
    micButton.classList.add("on");
    micButton.textContent = "Micrófono activo";
    pick("listening");
  } catch {
    micButton.textContent = "No pude usar el micrófono";
  }
});

function micLevel() {
  if (!analyser) return -1;
  analyser.getByteTimeDomainData(samples);
  let sum = 0;
  for (const sample of samples) {
    const value = (sample - 128) / 128;
    sum += value * value;
  }
  return Math.min(1, Math.sqrt(sum / samples.length) * 6);
}

function fakeVoice(time: number, pace: number) {
  const syllables = Math.max(0, Math.sin(time * pace) * 0.6 + Math.sin(time * pace * 0.43 + 1.3) * 0.4);
  const phrase = Math.sin(time * 0.7) > -0.55 ? 1 : 0.1;
  return Math.min(1, syllables * phrase * (0.75 + Math.random() * 0.35));
}

function feed(now: number) {
  requestAnimationFrame(feed);
  const time = now / 1000;
  let level = 0;
  if (state === "listening") {
    const real = micLevel();
    level = real >= 0 ? real : fakeVoice(time, 9.5) * 0.8;
  } else if (state === "talking") {
    level = fakeVoice(time, 11);
  }
  big.setLevel(level);
  mini.setLevel(level);
}
requestAnimationFrame(feed);
