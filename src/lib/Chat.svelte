<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { api } from "./api";
  import { chat } from "./session.svelte";
  import { clean } from "./session.svelte";
  import { startRecording, toBase64, type Rec } from "./recorder";
  import { loadPrefs, savePrefs, speak, stopSpeaking, isSpeaking, beep, type VoicePrefs } from "./voice";
  import { startWake, type Wake } from "./wake";
  import MessageList from "./MessageList.svelte";
  import ModelPicker from "./ModelPicker.svelte";

  let {
    prefs = $bindable(),
    pendingApprovals = 0,
    onWoke,
  }: { prefs: VoicePrefs; pendingApprovals?: number; onWoke?: () => void } = $props();

  let input = $state("");
  let listening = $state(false);
  let transcribing = $state(false);
  let speaking = $state(false);
  let level = $state(0);
  let rec: Rec | null = null;
  let spoken = 0; // characters of the current reply already sent to the voice

  $effect(() => {
    savePrefs($state.snapshot(prefs) as VoicePrefs);
  });

  const examples = [
    "What is using my memory?",
    "Open Notepad",
    "Remember that my project deadline is Friday",
  ];

  // ---- speaking replies aloud, sentence by sentence while they stream
  function lastBoundary(t: string): number {
    const all = [...t.matchAll(/[.!?\n](\s|$)/g)];
    if (all.length === 0) return 0;
    const m = all[all.length - 1];
    return (m.index ?? 0) + 1;
  }

  function onIdle() {
    speaking = false;
    maybeListen();
  }

  function speakProgress(final: boolean) {
    if (!prefs.speak || chat.cur === null) return;
    const text = clean(chat.messages[chat.cur].text);
    const end = final ? text.length : lastBoundary(text);
    if (end > spoken) {
      speak(text.slice(spoken, end), prefs, onIdle);
      spoken = end;
      speaking = true;
    }
  }

  chat.hooks = {
    start: () => (spoken = 0),
    token: () => speakProgress(false),
    final: () => speakProgress(true),
  };

  function stopTalk() {
    stopSpeaking();
    speaking = false;
  }

  async function send(text = input) {
    const t = text.trim();
    if (!t || chat.busy) return;
    stopTalk();
    input = "";
    await chat.send(t);
    maybeListen();
  }

  // ---- microphone
  function micError(e: unknown): string {
    const m = String(e);
    if (m.includes("NotAllowed") || m.includes("Permission")) {
      return "Microphone blocked. Allow microphone access for Jern OS in Windows Settings > Privacy > Microphone.";
    }
    if (m.includes("NotFound")) return "No microphone found.";
    return m;
  }

  export async function toggleMic() {
    if (listening) {
      rec?.stop();
      return;
    }
    if (chat.busy || transcribing) return;
    stopTalk();
    try {
      listening = true;
      level = 0;
      rec = startRecording({ onLevel: (v) => (level = v) });
      const wav = await rec.done;
      listening = false;
      level = 0;
      if (!wav) return; // nobody spoke
      transcribing = true;
      const text = await api.transcribe(toBase64(wav));
      transcribing = false;
      if (!text) return;
      if (prefs.autoSend) await send(text);
      else input = text;
    } catch (e) {
      listening = false;
      transcribing = false;
      level = 0;
      chat.messages.push({ role: "note", text: micError(e), ok: false });
    }
  }

  // Hands-free mode: listen again once the reply has been spoken.
  function maybeListen() {
    if (
      prefs.conversation &&
      !chat.busy &&
      !listening &&
      !transcribing &&
      !isSpeaking() &&
      pendingApprovals === 0
    ) {
      toggleMic();
    }
  }

  // ---- wake word: say "Hey Jern", then your request (in the same breath or after the chime)
  let wake: Wake | null = null;
  let wakeState = $state<"off" | "listening" | "checking">("off");

  async function startWakeWord() {
    stopWakeWord();
    try {
      const s = await api.getSettings();
      if (s.stt_mode !== "local") {
        chat.messages.push({
          role: "note",
          text: "Wake word needs offline speech. Choose Offline (whisper.cpp) in Settings > Speech input, or run the setup wizard.",
          ok: false,
        });
        prefs.wake = false;
        return;
      }
      const words = s.wake_words.split(",").map((w) => w.trim()).filter(Boolean);
      wake = await startWake({
        words,
        paused: () => chat.busy || listening || transcribing || speaking || pendingApprovals > 0,
        onState: (st) => (wakeState = st),
        onError: (m) => {
          chat.messages.push({ role: "note", text: m, ok: false });
          prefs.wake = false;
        },
        onWake: (rest) => woke(rest),
      });
    } catch (e) {
      chat.messages.push({ role: "note", text: micError(e), ok: false });
      prefs.wake = false;
    }
  }

  function stopWakeWord() {
    wake?.stop();
    wake = null;
    wakeState = "off";
  }

  async function woke(rest: string) {
    onWoke?.(); // switch to the Chat space
    api.showWindow().catch(() => {});
    beep();
    if (rest.split(/\s+/).filter(Boolean).length >= 2) await send(rest); // "Hey Jern, open Notepad"
    else await toggleMic(); // "Hey Jern" ... then listen for the request
  }

  $effect(() => {
    const on = prefs.wake;
    untrack(() => {
      if (on) startWakeWord();
      else stopWakeWord();
    });
  });

  onDestroy(stopWakeWord);

  function onKey(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  }
</script>

<div class="chatview">
  <div class="list">
    <MessageList
      session={chat}
      hint="Type or talk. I can browse your files, open apps, run commands, and keep notes. I ask before changing anything."
      {examples}
      onExample={(t) => send(t)}
    />
  </div>

  <div class="voice">
    <button class="mic" class:on={listening} onclick={toggleMic} disabled={chat.busy || transcribing} aria-pressed={listening}>
      {listening ? "Stop" : transcribing ? "Transcribing" : "Talk"}
    </button>
    <div class="meter" aria-hidden="true"><div style:width="{Math.min(100, level * 900)}%"></div></div>
    <label class="tg">
      <input
        type="checkbox"
        bind:checked={prefs.speak}
        onchange={() => {
          if (!prefs.speak) {
            prefs.conversation = false;
            stopTalk();
          }
        }}
      />
      Read aloud
    </label>
    <label class="tg">
      <input
        type="checkbox"
        bind:checked={prefs.conversation}
        onchange={() => {
          if (prefs.conversation) {
            prefs.speak = true;
            maybeListen();
          }
        }}
      />
      Hands-free
    </label>
    <label class="tg" title="Say &quot;Hey Jern&quot; to start talking. Needs offline speech.">
      <input type="checkbox" bind:checked={prefs.wake} />
      Wake word{wakeState === "listening" ? " (listening)" : wakeState === "checking" ? " (checking)" : ""}
    </label>
    {#if speaking}
      <button class="ghost" onclick={stopTalk}>Stop talking</button>
    {/if}
  </div>

  <form class="composer" onsubmit={(e) => { e.preventDefault(); send(); }}>
    <textarea
      rows="1"
      placeholder="Type, or press Talk (Ctrl+Alt+Space works from anywhere)"
      bind:value={input}
      onkeydown={onKey}
      aria-label="Message"
    ></textarea>
    <div class="row">
      <ModelPicker />
      {#if chat.busy}
        <button type="button" class="stop" onclick={() => api.stop()}>Stop</button>
      {:else}
        <button type="submit" disabled={!input.trim()}>Send</button>
      {/if}
    </div>
  </form>
</div>

<style>
  .chatview { display: grid; grid-template-rows: minmax(0, 1fr) auto auto; height: 100%; max-width: 860px; margin: 0 auto; width: 100%; }
  .list { min-height: 0; }
  .voice { display: flex; align-items: center; gap: 12px; padding: 8px 16px; border-top: 1px solid var(--line); flex-wrap: wrap; }
  .mic { background: var(--raise); border: 1px solid var(--line); border-radius: 8px; padding: 5px 16px; min-width: 104px; font-weight: 600; }
  .mic:hover:not(:disabled) { border-color: var(--signal); }
  .mic.on { background: var(--stop); border-color: var(--stop); color: #1a0508; }
  .meter { width: 90px; height: 6px; background: var(--line); border-radius: 3px; overflow: hidden; }
  .meter div { height: 100%; background: var(--ok); transition: width 0.08s linear; }
  .tg { display: inline-flex; align-items: center; gap: 6px; color: var(--dim); font-size: 12px; }
  .ghost { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 3px 10px; font-size: 12px; }
  .composer { padding: 6px 16px 14px; }
  textarea { width: 100%; resize: none; max-height: 140px; background: var(--panel); border: 1px solid var(--line); border-radius: 10px; padding: 10px 12px; }
  textarea:focus { border-color: var(--dim); outline: none; }
  .row { display: flex; align-items: center; justify-content: flex-end; gap: 10px; margin-top: 6px; }
  .row .stop { background: var(--stop); color: #1a0508; }
  .row button { background: var(--signal); border: none; border-radius: 8px; padding: 5px 18px; color: #1a1204; font-weight: 600; }
</style>
