<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Settings, type ToolInfo, type AuditRow, type CloudProvider, type NoteRow } from "./api";
  import { open } from "@tauri-apps/plugin-dialog";
  import ExtensionsPanel from "./ExtensionsPanel.svelte";
  import type { UpdateInfo } from "./api";
  import { listVoices, speak, stopSpeaking, type VoicePrefs } from "./voice";

  let {
    onClose,
    prefs = $bindable(),
    onSaved,
    onWizard,
  }: { onClose: () => void; prefs: VoicePrefs; onSaved?: () => void; onWizard?: () => void } = $props();

  let s = $state<Settings | null>(null);
  let tools = $state<ToolInfo[]>([]);
  let audit = $state<AuditRow[]>([]);
  let voices = $state<SpeechSynthesisVoice[]>([]);
  let saved = $state(false);
  let upd = $state<UpdateInfo | null>(null);
  let updMsg = $state("");
  let updBusy = $state(false);
  let secrets = $state<{ available: boolean; store: string } | null>(null);
  let notes = $state<NoteRow[]>([]);
  let noteQuery = $state("");
  let newNote = $state("");
  let armedNote = $state(0);
  let memInfo = $state("");
  let memBusy = $state(false);

  // Model names change often: check your provider's model list if one stops working.
  const presets: Omit<CloudProvider, "api_key" | "enabled">[] = [
    { name: "OpenAI", kind: "openai", base_url: "https://api.openai.com/v1", model: "gpt-4o-mini" },
    { name: "Gemini", kind: "openai", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-2.0-flash" },
    { name: "Groq", kind: "openai", base_url: "https://api.groq.com/openai/v1", model: "llama-3.3-70b-versatile" },
    { name: "OpenRouter", kind: "openai", base_url: "https://openrouter.ai/api/v1", model: "openrouter/auto" },
    { name: "DeepSeek", kind: "openai", base_url: "https://api.deepseek.com", model: "deepseek-chat" },
    { name: "Mistral", kind: "openai", base_url: "https://api.mistral.ai/v1", model: "mistral-small-latest" },
    { name: "Anthropic", kind: "anthropic", base_url: "https://api.anthropic.com", model: "claude-haiku-5-5" },
    { name: "LM Studio", kind: "openai", base_url: "http://127.0.0.1:1234/v1", model: "local-model" },
    { name: "Custom", kind: "openai", base_url: "", model: "" },
  ];

  onMount(async () => {
    s = await api.getSettings();
    tools = await api.tools();
    try {
      const ext = await api.extTools();
      tools = [...tools, ...ext.map((e) => ({ name: e.name, description: `${e.description} (${e.source})`, risk: "ask" }))];
      secrets = await api.secretsStatus();
    } catch { /* optional */ }
    audit = await api.audit(30);
    voices = await listVoices();
  });

  function addPreset(p: (typeof presets)[number]) {
    if (!s) return;
    let name = p.name;
    let n = 2;
    while (s.cloud.some((c) => c.name === name)) name = `${p.name} ${n++}`;
    s.cloud.push({ ...p, name, api_key: "", enabled: true });
    if (!s.preferred) s.preferred = name;
  }

  function removeProvider(i: number) {
    if (!s) return;
    const [gone] = s.cloud.splice(i, 1);
    if (s.preferred === gone.name) s.preferred = s.cloud[0]?.name ?? "";
    if (s.stt_provider === gone.name) s.stt_provider = "";
  }

  async function save() {
    if (!s) return;
    await api.saveSettings($state.snapshot(s) as Settings);
    saved = true;
    setTimeout(() => (saved = false), 1500);
    onSaved?.();
  }

  async function browse() {
    if (!s) return;
    const dir = await open({ directory: true, multiple: false, title: "Choose your project folder" });
    if (typeof dir === "string") s.workspace = dir;
  }

  async function loadNotes() {
    try {
      notes = await api.notesList(noteQuery.trim() || null, 60);
    } catch (e) {
      memInfo = String(e);
    }
  }

  async function addNote() {
    const t = newNote.trim();
    if (!t) return;
    memInfo = "";
    try {
      memInfo = await api.notesAdd(t);
      newNote = "";
      await loadNotes();
    } catch (e) {
      memInfo = String(e);
    }
  }

  async function delNote(id: number) {
    if (armedNote !== id) {
      armedNote = id;
      return;
    }
    armedNote = 0;
    try {
      await api.notesDelete(id);
      await loadNotes();
    } catch (e) {
      memInfo = String(e);
    }
  }

  async function reindex() {
    memBusy = true;
    memInfo = "Indexing";
    try {
      await save(); // use the settings shown on screen
      const r = await api.notesReindex();
      memInfo = r.remaining ? `Indexed ${r.indexed} notes, ${r.remaining} could not be indexed.` : `Indexed ${r.indexed} notes. All notes can now be found by meaning.`;
      await loadNotes();
    } catch (e) {
      memInfo = String(e);
    }
    memBusy = false;
  }

  async function checkUpdate() {
    updBusy = true;
    updMsg = "Checking";
    upd = null;
    try {
      await save(); // use the repository shown on screen
      upd = await api.updateCheck();
      updMsg = upd.newer ? `Version ${upd.latest} is available (you have ${upd.current}).` : `You have the latest version (${upd.current}).`;
    } catch (e) {
      updMsg = String(e);
    }
    updBusy = false;
  }

  async function installUpd() {
    if (!upd?.asset_url) return;
    updBusy = true;
    updMsg = "Downloading. Jern OS will close when the installer starts.";
    try {
      await api.updateInstall(upd.asset_url);
    } catch (e) {
      updMsg = String(e);
      updBusy = false;
    }
  }

  function setPolicy(name: string, v: string) {
    if (!s) return;
    if (v === "default") delete s.tool_policy[name];
    else s.tool_policy[name] = v;
  }

  function testVoice() {
    stopSpeaking();
    speak("Hello, I am Jern OS. This is how I will sound.", prefs);
  }

  const when = (ts: number) => new Date(ts * 1000).toLocaleTimeString();
</script>

<aside class="drawer" aria-label="Settings">
  <header>
    <h2>Settings</h2>
    <button class="x" onclick={onClose} aria-label="Close settings">Close</button>
  </header>

  {#if s}
    <details>
      <summary>Project folder and setup</summary>
      <label>Project folder (used by Cowork)
        <div class="pick">
          <input bind:value={s.workspace} placeholder="D:\projects\my-app" />
          <button class="x" onclick={browse}>Browse</button>
        </div>
      </label>
      <p class="hint">Downloads folder: {s.data_dir || "not set yet"}</p>
      <label>Browser program for browser control (optional)
        <input bind:value={s.browser_path} placeholder="auto: Microsoft Edge, or Chrome" />
      </label>
      <button class="x" onclick={onWizard}>Open the setup and uninstall wizard</button>
    </details>

    <details open>
      <summary>Where the AI runs</summary>
      <label>Mode
        <select bind:value={s.provider}>
          <option value="auto">Automatic (local when there is room, otherwise cloud)</option>
          <option value="local">Always local</option>
          <option value="cloud">Always cloud</option>
        </select>
      </label>
      <p class="hint">If one model fails, the next one is tried automatically.</p>
    </details>

    <details>
      <summary>Local model (Ollama)</summary>
      <label>Model
        <input bind:value={s.ollama_model} placeholder="qwen2.5:1.5b" />
      </label>
      <label>Ollama address
        <input bind:value={s.ollama_url} />
      </label>
      <div class="two">
        <label>Unload after idle
          <input bind:value={s.keep_alive} placeholder="60s" />
        </label>
        <label>Context size
          <input type="number" min="1024" step="512" bind:value={s.num_ctx} />
        </label>
      </div>
    </details>

    <details open>
      <summary>Cloud providers ({s.cloud.length})</summary>
      <div class="presets">
        {#each presets as p}
          <button onclick={() => addPreset(p)}>+ {p.name}</button>
        {/each}
      </div>

      {#each s.cloud as p, i (i)}
        <div class="prov">
          <div class="prow">
            <strong>{p.name}</strong>
            <label class="inline"><input type="checkbox" bind:checked={p.enabled} /> On</label>
            <label class="inline"><input type="radio" name="preferred" value={p.name} bind:group={s.preferred} /> Use first</label>
            <button class="x" onclick={() => removeProvider(i)}>Remove</button>
          </div>
          <label>API address
            <input bind:value={p.base_url} />
          </label>
          <label>API key
            <input type="password" bind:value={p.api_key} autocomplete="off" />
          </label>
          <label>Model
            <input bind:value={p.model} />
          </label>
        </div>
      {/each}
      <p class="hint">
        {#if secrets?.available}
          API keys are stored in {secrets.store}, not in the settings file.
        {:else}
          The system secret store is not available, so keys stay in the settings file. Use keys with a spending limit.
        {/if}
        Most providers work through the OpenAI-compatible type.
      </p>
    </details>

    <details>
      <summary>Speech input (microphone)</summary>
      <label>Speech engine
        <select bind:value={s.stt_mode}>
          <option value="off">Off</option>
          <option value="cloud">Cloud Whisper (OpenAI, Groq, ...)</option>
          <option value="local">Offline (whisper.cpp)</option>
        </select>
      </label>
      {#if s.stt_mode === "cloud"}
        <label>Provider
          <select bind:value={s.stt_provider}>
            <option value="">Choose one</option>
            {#each s.cloud.filter((c) => c.kind !== "anthropic") as c}
              <option value={c.name}>{c.name}</option>
            {/each}
          </select>
        </label>
        <label>Speech model
          <input bind:value={s.stt_model} placeholder="whisper-1" />
        </label>
        <p class="hint">OpenAI uses whisper-1. Groq offers a free Whisper model: check its model list for the exact name.</p>
      {/if}
      {#if s.stt_mode === "local"}
        <label>whisper-cli program (full path)
          <input bind:value={s.whisper_path} placeholder="D:\whisper\whisper-cli.exe" />
        </label>
        <label>Model file (full path)
          <input bind:value={s.whisper_model} placeholder="D:\whisper\ggml-tiny.en.bin" />
        </label>
        <p class="hint">Offline mode uses about 150 to 300 MB while listening and none otherwise.</p>
      {/if}
      <label>Language
        <input bind:value={s.stt_language} placeholder="auto, en, hi, ar ..." />
      </label>
      <label>Wake word spellings
        <input bind:value={s.wake_words} placeholder="hey jern, jern, jurn" />
      </label>
      <p class="hint">Turn the wake word on with the Wake word box in Chat. It works only with Offline speech, so nothing you say is uploaded. If it mishears the name, add what you see it write, separated by commas.</p>
    </details>

    <details ontoggle={(e) => { if ((e.currentTarget as HTMLDetailsElement).open) loadNotes(); }}>
      <summary>Memory (notes)</summary>
      <label>Search by meaning
        <select bind:value={s.embed_mode}>
          <option value="off">Off (match words only)</option>
          <option value="local">On, with a small local model (Ollama)</option>
          <option value="cloud">On, with a cloud provider</option>
        </select>
      </label>
      {#if s.embed_mode !== "off"}
        <label>Embedding model
          <input bind:value={s.embed_model} placeholder={s.embed_mode === "local" ? "all-minilm" : "text-embedding-3-small"} />
        </label>
        {#if s.embed_mode === "cloud"}
          <label>Provider
            <select bind:value={s.embed_provider}>
              <option value="">Choose one</option>
              {#each s.cloud.filter((c) => c.kind !== "anthropic") as c}<option value={c.name}>{c.name}</option>{/each}
            </select>
          </label>
        {/if}
        <label class="inline"><input type="checkbox" bind:checked={s.auto_recall} /> Use matching notes automatically in Chat</label>
        {#if s.auto_recall}
          <label>Match strictness {s.recall_threshold.toFixed(2)}
            <input type="range" min="0.2" max="0.8" step="0.05" bind:value={s.recall_threshold} />
          </label>
        {/if}
        <p class="hint">
          {#if s.embed_mode === "local"}
            Local: run <code>ollama pull {s.embed_model || "all-minilm"}</code> once (about 45 MB). Notes never leave this PC.
          {:else}
            Cloud: every note you save, and your questions when automatic notes are on, are sent to that provider to be turned into numbers.
          {/if}
          Press Save settings, then Index my notes now.
        </p>
        <button class="x" onclick={reindex} disabled={memBusy}>Index my notes now</button>
      {/if}
      {#if memInfo}<p class="hint">{memInfo}</p>{/if}

      <div class="pick" style="margin-top:10px">
        <input bind:value={newNote} placeholder="Add a note" aria-label="New note" onkeydown={(e) => { if (e.key === "Enter") addNote(); }} />
        <button class="x" onclick={addNote} disabled={!newNote.trim()}>Add</button>
      </div>
      <div class="pick" style="margin-top:6px">
        <input bind:value={noteQuery} placeholder="Search notes" aria-label="Search notes" onkeydown={(e) => { if (e.key === "Enter") loadNotes(); }} />
        <button class="x" onclick={loadNotes}>Search</button>
      </div>
      {#each notes as n (n.id)}
        <div class="nrow">
          <div class="ntext">{n.text}<div class="nmeta">{n.ts ? new Date(n.ts * 1000).toLocaleDateString() : ""}{s.embed_mode !== "off" ? (n.indexed ? " · indexed" : " · not indexed") : ""}</div></div>
          <button class="x" class:armed={armedNote === n.id} onclick={() => delNote(n.id)} aria-label="Delete note">{armedNote === n.id ? "Sure?" : "Delete"}</button>
        </div>
      {/each}
      {#if notes.length === 0}<p class="hint">No notes yet. Say "remember that ..." in Chat, or add one above.</p>{/if}
    </details>

    <details>
      <summary>Spoken replies</summary>
      <label class="inline"><input type="checkbox" bind:checked={prefs.speak} /> Read replies aloud</label>
      <label class="inline"><input type="checkbox" bind:checked={prefs.autoSend} /> Send what I say without pressing Send</label>
      <label>Voice
        <select bind:value={prefs.voice}>
          <option value="">System default</option>
          {#each voices as v}
            <option value={v.name}>{v.name} ({v.lang})</option>
          {/each}
        </select>
      </label>
      <label>Speed {prefs.rate.toFixed(1)}x
        <input type="range" min="0.7" max="1.4" step="0.1" bind:value={prefs.rate} />
      </label>
      <button class="x" onclick={testVoice}>Test voice</button>
    </details>

    <details>
      <summary>Updates</summary>
      <label>GitHub repository with your releases
        <input bind:value={s.update_repo} placeholder="yourname/jern-os" />
      </label>
      <label class="inline"><input type="checkbox" bind:checked={s.update_check} /> Look for a newer version once a day</label>
      <p class="hint">Uses the latest release of that repository. Only use a repository you control: the installer is not signed with a separate update key.</p>
      <button class="x" onclick={checkUpdate} disabled={updBusy}>Check now</button>
      {#if upd?.newer && upd.asset_url}
        <button class="x" onclick={installUpd} disabled={updBusy}>Download and install {upd.latest}</button>
      {/if}
      {#if updMsg}<p class="hint">{updMsg}</p>{/if}
      {#if upd?.newer && upd.notes}<p class="hint">{upd.notes}</p>{/if}
    </details>

    <details>
      <summary>Plugins and tool servers</summary>
      <ExtensionsPanel bind:servers={s.mcp_servers} bind:disabled={s.plugins_disabled} onSave={save} />
    </details>

    <details>
      <summary>Tool permissions</summary>
      {#each tools as t (t.name)}
        <div class="tool">
          <div>
            <div class="tname">{t.name}</div>
            <div class="tdesc">{t.description}</div>
          </div>
          <select
            aria-label="Permission for {t.name}"
            value={s.tool_policy[t.name] ?? "default"}
            onchange={(e) => setPolicy(t.name, (e.currentTarget as HTMLSelectElement).value)}
          >
            <option value="default">Default ({t.risk === "safe" ? "allow" : t.risk})</option>
            <option value="allow">Always allow</option>
            <option value="ask">Ask each time</option>
            <option value="deny">Never</option>
          </select>
        </div>
      {/each}
    </details>

    <div class="savebar">
      <button class="save" onclick={save}>{saved ? "Saved" : "Save settings"}</button>
    </div>
  {/if}

  <details>
    <summary>Recent activity</summary>
    {#if audit.length === 0}
      <p class="hint">Every tool the assistant runs is logged here.</p>
    {:else}
      {#each audit as a}
        <div class="log">
          <span class="when">{when(a.ts)}</span>
          <span class="lname">{a.tool}</span>
          <span class="ldec">{a.decision}</span>
        </div>
      {/each}
    {/if}
  </details>
</aside>

<style>
  .drawer { position: fixed; top: 0; right: 0; bottom: 0; width: min(420px, 100%); background: var(--panel); border-left: 1px solid var(--line); overflow-y: auto; z-index: 10; padding: 0 18px 24px; animation: slide 0.18s ease-out; }
  header { display: flex; align-items: center; justify-content: space-between; position: sticky; top: 0; background: var(--panel); padding: 14px 0 10px; z-index: 1; }
  h2 { margin: 0; font-size: 16px; }
  details { border-top: 1px solid var(--line); padding: 10px 0; }
  summary { cursor: pointer; font-weight: 600; font-size: 13px; padding: 2px 0 8px; }
  label { display: block; margin-bottom: 10px; color: var(--dim); font-size: 12px; }
  label.inline { display: inline-flex; align-items: center; gap: 6px; margin-right: 12px; color: var(--text); }
  label.inline input { width: auto; margin: 0; }
  input, select { display: block; width: 100%; margin-top: 4px; padding: 6px 8px; background: var(--ink); border: 1px solid var(--line); border-radius: 6px; color: var(--text); }
  input[type="range"] { padding: 0; }
  .nrow { display: flex; align-items: flex-start; gap: 8px; padding: 6px 0; border-bottom: 1px solid var(--line); }
  .ntext { flex: 1; min-width: 0; font-size: 13px; word-break: break-word; }
  .nmeta { color: var(--dim); font-size: 11px; }
  .x.armed { color: var(--stop); border-color: var(--stop); }
  code { font-family: var(--mono); font-size: 11px; background: var(--ink); padding: 0 4px; border-radius: 4px; }
  .pick { display: flex; gap: 8px; }
  .pick input { margin-top: 0; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .hint { color: var(--dim); font-size: 12px; margin: 4px 0 0; }
  .x { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 3px 10px; font-size: 12px; }
  .x:hover { border-color: var(--dim); }
  .presets { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 12px; }
  .presets button { background: var(--raise); border: 1px solid var(--line); border-radius: 6px; padding: 3px 9px; font-size: 12px; }
  .presets button:hover { border-color: var(--signal); }
  .prov { background: var(--ink); border: 1px solid var(--line); border-radius: 8px; padding: 10px; margin-bottom: 10px; }
  .prow { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; margin-bottom: 8px; }
  .prow strong { margin-right: auto; }
  .tool { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 8px 0; border-bottom: 1px solid var(--line); }
  .tool select { width: 150px; margin: 0; }
  .tname { font-family: var(--mono); font-size: 12px; }
  .tdesc { color: var(--dim); font-size: 12px; }
  .savebar { position: sticky; bottom: 0; background: var(--panel); padding: 12px 0; border-top: 1px solid var(--line); }
  .save { width: 100%; padding: 8px; border-radius: 8px; background: var(--signal); border: none; color: #1a1204; font-weight: 600; }
  .log { display: grid; grid-template-columns: 78px 1fr auto; gap: 8px; font-size: 12px; padding: 3px 0; }
  .when { color: var(--dim); font-family: var(--mono); }
  .lname { font-family: var(--mono); }
  .ldec { color: var(--dim); }
  @keyframes slide { from { transform: translateX(24px); opacity: 0; } to { transform: none; opacity: 1; } }
</style>
