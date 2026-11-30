// Microphone capture -> 16 kHz mono WAV, with automatic stop after you finish speaking.

export type Rec = { done: Promise<Uint8Array | null>; stop: () => void };

type Opts = {
  silenceMs?: number; // stop this long after speech ends
  maxMs?: number; // hard limit
  onLevel?: (rms: number) => void;
};

export function encodeWav(chunks: Float32Array[], rate: number): Uint8Array {
  let len = 0;
  for (const c of chunks) len += c.length;
  const buf = new ArrayBuffer(44 + len * 2);
  const v = new DataView(buf);
  const w = (o: number, s: string) => {
    for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i));
  };
  w(0, "RIFF");
  v.setUint32(4, 36 + len * 2, true);
  w(8, "WAVE");
  w(12, "fmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true); // PCM
  v.setUint16(22, 1, true); // mono
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  w(36, "data");
  v.setUint32(40, len * 2, true);
  let o = 44;
  for (const c of chunks) {
    for (let i = 0; i < c.length; i++) {
      const s = Math.max(-1, Math.min(1, c[i]));
      v.setInt16(o, s < 0 ? s * 0x8000 : s * 0x7fff, true);
      o += 2;
    }
  }
  return new Uint8Array(buf);
}

export function toBase64(bytes: Uint8Array): string {
  let s = "";
  const step = 0x4000;
  for (let i = 0; i < bytes.length; i += step) {
    s += String.fromCharCode(...bytes.subarray(i, i + step));
  }
  return btoa(s);
}

export function startRecording(opts: Opts = {}): Rec {
  const silenceMs = opts.silenceMs ?? 1400;
  const maxMs = opts.maxMs ?? 30000;
  const noSpeechMs = 8000;
  const THRESHOLD = 0.015;

  let finish: () => void = () => {};
  let stopRequested = false;

  const done = (async (): Promise<Uint8Array | null> => {
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true },
    });
    const ctx = new AudioContext({ sampleRate: 16000 });
    await ctx.resume();
    const src = ctx.createMediaStreamSource(stream);
    const proc = ctx.createScriptProcessor(4096, 1, 1);
    const chunks: Float32Array[] = [];
    let heard = false;
    let ended = false;
    let lastVoice = performance.now();
    const t0 = performance.now();

    return new Promise<Uint8Array | null>((resolve) => {
      const end = () => {
        if (ended) return;
        ended = true;
        proc.onaudioprocess = null;
        proc.disconnect();
        src.disconnect();
        stream.getTracks().forEach((t) => t.stop());
        ctx.close();
        resolve(heard ? encodeWav(chunks, 16000) : null);
      };
      finish = end;

      proc.onaudioprocess = (e: AudioProcessingEvent) => {
        const data = e.inputBuffer.getChannelData(0);
        chunks.push(new Float32Array(data));
        let sum = 0;
        for (let i = 0; i < data.length; i++) sum += data[i] * data[i];
        const rms = Math.sqrt(sum / data.length);
        opts.onLevel?.(rms);

        const now = performance.now();
        if (rms > THRESHOLD) {
          heard = true;
          lastVoice = now;
        }
        if (heard && now - lastVoice > silenceMs) end();
        else if (!heard && now - t0 > noSpeechMs) end();
        else if (now - t0 > maxMs) end();
      };

      src.connect(proc);
      proc.connect(ctx.destination); // required for the processor to run; it outputs silence
      if (stopRequested) end();
    });
  })();

  return {
    done,
    stop: () => {
      stopRequested = true;
      finish();
    },
  };
}
