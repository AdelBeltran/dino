export function fold(text: string) {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

function token(word: string) {
  return fold(word).replace(/[^\p{L}\p{N}]+/gu, "");
}

export function commandAfterName(transcript: string, name: string) {
  const words = transcript.trim().split(/\s+/).filter(Boolean);
  const wake = name.trim().split(/\s+/).map(token).filter(Boolean);
  if (!wake.length || !words.length) return { awake: false, command: "" };
  const tokens = words.map(token);
  for (let index = 0; index <= tokens.length - wake.length; index += 1) {
    if (!wake.every((part, offset) => tokens[index + offset] === part)) continue;
    let cursor = index + wake.length;
    while (
      cursor + wake.length <= tokens.length &&
      wake.every((part, offset) => tokens[cursor + offset] === part)
    ) {
      cursor += wake.length;
    }
    const command = words
      .slice(cursor)
      .join(" ")
      .replace(/^[\s,.;:!?¿¡-]+/, "")
      .trim();
    return { awake: true, command };
  }
  return { awake: false, command: "" };
}

export type SpeechEngine = {
  lang: string;
  continuous: boolean;
  interimResults: boolean;
  onresult: ((event: SpeechResultEvent) => void) | null;
  onerror: ((event: { error: string }) => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
};

type SpeechResultEvent = {
  resultIndex: number;
  results: ArrayLike<{ isFinal: boolean; 0: { transcript: string } }>;
};

let chimeAt = 0;

export async function playChime(ctx: AudioContext | null) {
  if (!ctx) return;
  const mark = performance.now();
  if (mark - chimeAt < 800) return;
  chimeAt = mark;
  if (ctx.state !== "running") {
    try {
      await ctx.resume();
    } catch {
      chimeAt = 0;
      return;
    }
  }
  const start = ctx.currentTime + 0.02;
  const tone = ctx.createOscillator();
  const gain = ctx.createGain();
  tone.type = "sine";
  tone.frequency.value = 784;
  gain.gain.setValueAtTime(0.0001, start);
  gain.gain.exponentialRampToValueAtTime(0.32, start + 0.015);
  gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.16);
  tone.connect(gain);
  gain.connect(ctx.destination);
  tone.start(start);
  tone.stop(start + 0.18);
}

export function speechEngine(): (new () => SpeechEngine) | null {
  const host = window as Window & {
    SpeechRecognition?: new () => SpeechEngine;
    webkitSpeechRecognition?: new () => SpeechEngine;
  };
  return host.SpeechRecognition ?? host.webkitSpeechRecognition ?? null;
}
