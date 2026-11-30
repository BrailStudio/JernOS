// Spoken replies using the voices built into Windows (no extra RAM, no download).

export type VoicePrefs = {
  speak: boolean; // read replies aloud
  voice: string; // voice name ("" = system default)
  rate: number; // 0.7 - 1.4
  autoSend: boolean; // send what I said without pressing Send
  conversation: boolean; // hands-free: listen again after each spoken reply
  wake: boolean; // listen for "Hey Jern" (offline speech only)
};

const KEY = "jern.voice";

export const defaultPrefs: VoicePrefs = {
  speak: false,
  voice: "",
  rate: 1,
  autoSend: true,
  conversation: false,
  wake: false,
};

export function loadPrefs(): VoicePrefs {
  try {
    return { ...defaultPrefs, ...JSON.parse(localStorage.getItem(KEY) ?? "{}") };
  } catch {
    return { ...defaultPrefs };
  }
}

export function savePrefs(p: VoicePrefs) {
  try {
    localStorage.setItem(KEY, JSON.stringify(p));
  } catch {
    /* storage unavailable */
  }
}

export function listVoices(): Promise<SpeechSynthesisVoice[]> {
  return new Promise((resolve) => {
    if (!("speechSynthesis" in window)) return resolve([]);
    const now = speechSynthesis.getVoices();
    if (now.length) return resolve(now);
    speechSynthesis.onvoiceschanged = () => resolve(speechSynthesis.getVoices());
    setTimeout(() => resolve(speechSynthesis.getVoices()), 1500);
  });
}

let pending = 0;
let generation = 0;

/** Queue text to be spoken. `onIdle` runs when everything queued has been said. */
export function speak(text: string, prefs: VoicePrefs, onIdle?: () => void) {
  const t = text.trim();
  if (!t || !("speechSynthesis" in window)) return;
  const u = new SpeechSynthesisUtterance(t);
  u.rate = prefs.rate;
  const v = speechSynthesis.getVoices().find((x) => x.name === prefs.voice);
  if (v) u.voice = v;

  const gen = generation;
  pending++;
  const done = () => {
    if (gen !== generation) return; // cancelled
    pending = Math.max(0, pending - 1);
    if (pending === 0) onIdle?.();
  };
  u.onend = done;
  u.onerror = done;
  speechSynthesis.speak(u);
}

export function stopSpeaking() {
  generation++;
  pending = 0;
  if ("speechSynthesis" in window) speechSynthesis.cancel();
}

export const isSpeaking = () => pending > 0;

let beepCtx: AudioContext | null = null;

/** A short rising two-note chime: "I am listening". */
export function beep() {
  try {
    beepCtx ??= new AudioContext();
    const ctx = beepCtx;
    void ctx.resume();
    const t0 = ctx.currentTime;
    [660, 880].forEach((f, i) => {
      const o = ctx.createOscillator();
      const g = ctx.createGain();
      o.frequency.value = f;
      g.gain.setValueAtTime(0.0001, t0 + i * 0.11);
      g.gain.exponentialRampToValueAtTime(0.15, t0 + i * 0.11 + 0.02);
      g.gain.exponentialRampToValueAtTime(0.0001, t0 + i * 0.11 + 0.1);
      o.connect(g).connect(ctx.destination);
      o.start(t0 + i * 0.11);
      o.stop(t0 + i * 0.11 + 0.12);
    });
  } catch {
    /* no audio output */
  }
}
