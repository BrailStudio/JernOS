// Wake word: "Hey Jern". Runs entirely on this PC.
//
// How it stays light: a tiny volume detector (no model) waits for a short burst of speech
// (half a second to five seconds). Only then is that one clip checked by the offline speech
// engine. Longer speech (a conversation, the TV) is ignored, and nothing is uploaded.
import { api } from "./api";
import { encodeWav, toBase64 } from "./recorder";

export type Wake = { stop: () => void };

type Opts = {
  words: string[]; // accepted spellings, for example ["hey jern", "jern", "jurn"]
  paused: () => boolean; // true while the assistant is talking, listening or working
  onWake: (rest: string) => void; // rest = anything said after the wake word
  onError: (message: string) => void;
  onState?: (s: "listening" | "checking") => void;
};

const RATE = 16000;
const THRESHOLD = 0.02;
const MIN_MS = 450;
const MAX_MS = 5000;
const END_SILENCE_MS = 600;
const COOLDOWN_MS = 1500;

const norm = (t: string) =>
  t.toLowerCase().replace(/[^\p{L}\p{N}\s]/gu, " ").replace(/\s+/g, " ").trim();
const esc = (w: string) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

export async function startWake(o: Opts): Promise<Wake> {
  const words = o.words.map(norm).filter(Boolean).sort((a, b) => b.length - a.length);
  if (words.length === 0) throw new Error("Add at least one wake word in Settings > Speech input.");
  const re = new RegExp("\\b(?:" + words.map(esc).join("|") + ")\\b");

  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  const ctx = new AudioContext({ sampleRate: RATE });
  await ctx.resume();
  const src = ctx.createMediaStreamSource(stream);
  const proc = ctx.createScriptProcessor(4096, 1, 1);

  let pre: Float32Array[] = [];
  let clip: Float32Array[] = [];
  let inSpeech = false;
  let lenMs = 0;
  let silenceMs = 0;
  let busy = false;
  let until = 0;
  let stopped = false;

  const reset = () => {
    inSpeech = false;
    clip = [];
    pre = [];
    lenMs = 0;
    silenceMs = 0;
  };

  function stop() {
    if (stopped) return;
    stopped = true;
    proc.onaudioprocess = null;
    proc.disconnect();
    src.disconnect();
    stream.getTracks().forEach((t) => t.stop());
    ctx.close();
  }

  async function check(chunks: Float32Array[]) {
    busy = true;
    o.onState?.("checking");
    try {
      const text = await api.transcribe(toBase64(encodeWav(chunks, RATE)), true);
      const n = norm(text);
      const m = re.exec(n);
      if (m) {
        // words said after the wake word, taken from the original text so case and symbols survive
        const used = n.slice(0, m.index + m[0].length).split(" ").filter(Boolean).length;
        const rest = text.trim().split(/\s+/).slice(used).join(" ").replace(/^[,.:;!?\-\s]+/, "");
        if (!stopped) o.onWake(rest);
      }
    } catch (e) {
      const msg = String(e);
      if (msg.includes("Wake word needs") || msg.includes("Set the whisper") || msg.includes("whisper failed")) {
        o.onError(msg);
        stop();
      }
      // "busy" and "too short" are normal: the clip is simply skipped
    } finally {
      busy = false;
      until = performance.now() + COOLDOWN_MS;
      if (!stopped) o.onState?.("listening");
    }
  }

  proc.onaudioprocess = (e: AudioProcessingEvent) => {
    if (stopped) return;
    const data = new Float32Array(e.inputBuffer.getChannelData(0));
    if (busy || performance.now() < until || o.paused()) {
      reset();
      return;
    }
    const ms = (data.length / RATE) * 1000;
    let sum = 0;
    for (let i = 0; i < data.length; i++) sum += data[i] * data[i];
    const rms = Math.sqrt(sum / data.length);

    if (!inSpeech) {
      pre.push(data); // keep a little audio from before the voice started
      if (pre.length > 2) pre.shift();
      if (rms > THRESHOLD) {
        inSpeech = true;
        clip = [...pre];
        lenMs = clip.length * ms;
        silenceMs = 0;
      }
      return;
    }

    clip.push(data);
    lenMs += ms;
    silenceMs = rms > THRESHOLD * 0.6 ? 0 : silenceMs + ms;
    if (silenceMs >= END_SILENCE_MS || lenMs >= MAX_MS) {
      const chunks = clip;
      const len = lenMs;
      reset();
      // too short is noise; too long is a conversation, not a wake phrase
      if (len >= MIN_MS && len < MAX_MS) void check(chunks);
    }
  };

  src.connect(proc);
  proc.connect(ctx.destination); // required for the processor to run; it outputs silence
  o.onState?.("listening");
  return { stop };
}
