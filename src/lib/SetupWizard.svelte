<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type SetupOptions, type SetupProgress, type SetupResult } from "./api";

  let { onClose, onDone, firstRun = false }: { onClose: () => void; onDone: () => void; firstRun?: boolean } = $props();

  let tab = $state<"setup" | "uninstall">("setup");
  let step = $state(0); // 0 folder, 1 downloads, 2 shortcuts, 3 install
  let running = $state(false);
  let finished = $state(false);
  let error = $state("");
  let progress = $state<SetupProgress>({ step: "", text: "", percent: 0 });
  let result = $state<SetupResult | null>(null);

  let opts = $state<SetupOptions>({
    data_dir: "",
    ollama: true,
    ollama_model: "qwen2.5:1.5b",
    embeddings: false,
    whisper: false,
    whisper_multilingual: false,
    desktop_shortcut: true,
    start_menu_shortcut: true,
    autostart: false,
  });

  let rm = $state({ shortcuts: true, autostart: true, delete_components: false, uninstall_ollama: false });
  let confirmText = $state("");
  let rmBusy = $state(false);
  let rmDone = $state<string[]>([]);
  let rmError = $state("");

  onMount(() => {
    api.getSettings().then(async (s) => {
      opts.data_dir = s.data_dir || (await api.defaultDataDir());
    });
    const sub = listen<SetupProgress>("setup-progress", (e) => (progress = e.payload));
    return () => { sub.then((off) => off()); };
  });

  async function browse() {
    const dir = await open({ directory: true, multiple: false, title: "Choose where Jern OS keeps its downloads" });
    if (typeof dir === "string") opts.data_dir = dir;
  }

  async function install() {
    step = 3;
    running = true;
    error = "";
    progress = { step: "start", text: "Starting", percent: 0 };
    try {
      result = await api.runSetup($state.snapshot(opts) as SetupOptions);
      finished = true;
      onDone();
    } catch (e) {
      error = String(e);
    }
    running = false;
  }

  async function skip() {
    const s = await api.getSettings();
    s.setup_done = true;
    await api.saveSettings(s);
    onDone();
    onClose();
  }

  async function uninstall() {
    rmBusy = true;
    rmError = "";
    try {
      rmDone = await api.runUninstall($state.snapshot(rm));
      onDone();
    } catch (e) {
      rmError = String(e);
    }
    rmBusy = false;
  }

  const canNext = $derived(step !== 0 || opts.data_dir.trim().length > 3);
  const needsConfirm = $derived(rm.delete_components && confirmText.trim().toUpperCase() !== "DELETE");
</script>

<div class="scrim">
  <div class="wiz" role="dialog" aria-labelledby="wz-title">
    <header>
      <h2 id="wz-title">{firstRun ? "Welcome to Jern OS" : "Setup and uninstall"}</h2>
      <div class="tabs" role="tablist">
        <button role="tab" aria-selected={tab === "setup"} class:on={tab === "setup"} onclick={() => (tab = "setup")}>Setup</button>
        <button role="tab" aria-selected={tab === "uninstall"} class:on={tab === "uninstall"} onclick={() => (tab = "uninstall")}>Uninstall</button>
      </div>
    </header>

    {#if tab === "setup"}
      <div class="dots" aria-hidden="true">
        {#each [0, 1, 2, 3] as i}<span class:on={i <= step}></span>{/each}
      </div>

      {#if step === 0}
        <h3>Where should Jern OS keep its downloads?</h3>
        <p>Models and speech files can be large. Pick a drive with free space, for example D:. The app itself is installed separately by the Windows installer.</p>
        <label>Folder
          <div class="pick">
            <input bind:value={opts.data_dir} />
            <button class="x" onclick={browse}>Browse</button>
          </div>
        </label>
        <p class="hint">Needs about 1 to 2 GB if you download a local model and offline speech.</p>
      {:else if step === 1}
        <h3>What do you want to download?</h3>
        <p>Skip everything if you will only use cloud providers. You can run this wizard again later.</p>
        <label class="inline"><input type="checkbox" bind:checked={opts.ollama} /> Local AI (Ollama and a small model)</label>
        {#if opts.ollama}
          <label class="sub">Model
            <input bind:value={opts.ollama_model} />
          </label>
          <p class="hint sub">qwen2.5:1.5b is about 1 GB and suits a 4 GB PC.</p>
          <label class="inline sub"><input type="checkbox" bind:checked={opts.embeddings} /> Smarter memory search (tiny model, about 45 MB)</label>
        {/if}
        <label class="inline"><input type="checkbox" bind:checked={opts.whisper} /> Offline speech input (whisper.cpp)</label>
        {#if opts.whisper}
          <label class="inline sub"><input type="radio" name="wl" value={false} bind:group={opts.whisper_multilingual} /> English only, about 75 MB</label>
          <label class="inline sub"><input type="radio" name="wl" value={true} bind:group={opts.whisper_multilingual} /> Many languages, about 140 MB</label>
        {/if}
      {:else if step === 2}
        <h3>Shortcuts</h3>
        <p>Choose what to add. You can remove them later from the Uninstall tab.</p>
        <label class="inline"><input type="checkbox" bind:checked={opts.desktop_shortcut} /> Desktop shortcut</label>
        <label class="inline"><input type="checkbox" bind:checked={opts.start_menu_shortcut} /> Start menu shortcut</label>
        <label class="inline"><input type="checkbox" bind:checked={opts.autostart} /> Start with Windows (quietly, in the tray)</label>
      {:else}
        <h3>{finished ? "All done" : error ? "Something went wrong" : "Setting up"}</h3>
        {#if running}
          <div class="bar"><div style:width="{progress.percent ?? 0}%" class:indet={progress.percent === null}></div></div>
          <p>{progress.text}</p>
          <p class="hint">Keep this window open. Large downloads can take a while.</p>
        {/if}
        {#if error}<p class="err">{error}</p>{/if}
        {#if result}
          {#if result.ollama_model}<p>Local model ready: {result.ollama_model}</p>{/if}
          {#if result.embed_model}<p>Memory search by meaning is on.</p>{/if}
          {#if result.whisper_path}<p>Offline speech ready. Speech input now uses it.</p>{/if}
          {#each result.warnings as w}<p class="err">{w}</p>{/each}
        {/if}
      {/if}

      <footer>
        {#if firstRun && step < 3}<button class="x" onclick={skip}>Skip for now</button>{/if}
        <span class="sp"></span>
        {#if step > 0 && step < 3}<button class="x" onclick={() => step--}>Back</button>{/if}
        {#if step < 2}
          <button class="go" disabled={!canNext} onclick={() => step++}>Next</button>
        {:else if step === 2}
          <button class="go" onclick={install}>Install</button>
        {:else if !running}
          <button class="go" onclick={() => { onDone(); onClose(); }}>Finish</button>
        {/if}
      </footer>
    {:else}
      <h3>Remove Jern OS components</h3>
      <p>Choose what to remove. To remove the app itself, use the Windows uninstaller below.</p>
      <label class="inline"><input type="checkbox" bind:checked={rm.shortcuts} /> Desktop and Start menu shortcuts</label>
      <label class="inline"><input type="checkbox" bind:checked={rm.autostart} /> Start with Windows</label>
      <label class="inline"><input type="checkbox" bind:checked={rm.uninstall_ollama} /> Uninstall Ollama (only if Jern OS installed it)</label>
      <label class="inline"><input type="checkbox" bind:checked={rm.delete_components} /> Delete the downloads folder (models, speech files)</label>
      {#if rm.delete_components}
        <label class="sub">Type DELETE to confirm
          <input bind:value={confirmText} placeholder="DELETE" />
        </label>
      {/if}
      {#each rmDone as d}<p class="ok">{d}</p>{/each}
      {#if rmError}<p class="err">{rmError}</p>{/if}
      <footer>
        <button class="x" onclick={async () => { try { await api.openUninstaller(); } catch (e) { rmError = String(e); } }}>Open the app uninstaller</button>
        <span class="sp"></span>
        <button class="go danger" onclick={uninstall} disabled={rmBusy || needsConfirm}>{rmBusy ? "Removing" : "Remove selected"}</button>
      </footer>
    {/if}

    {#if !firstRun}
      <button class="close" onclick={onClose} aria-label="Close">Close</button>
    {/if}
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgba(4, 7, 14, 0.78); display: flex; align-items: center; justify-content: center; z-index: 30; padding: 16px; }
  .wiz { position: relative; width: min(520px, 100%); max-height: 100%; overflow: auto; background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 20px 22px 18px; }
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin-bottom: 10px; flex-wrap: wrap; }
  h2 { margin: 0; font-size: 17px; }
  h3 { margin: 12px 0 6px; font-size: 15px; }
  p { margin: 0 0 10px; color: var(--dim); }
  .hint { font-size: 12px; }
  .ok { color: var(--ok); }
  .err { color: var(--stop); }
  .tabs { display: flex; background: var(--ink); border: 1px solid var(--line); border-radius: 8px; padding: 2px; }
  .tabs button { background: transparent; border: none; border-radius: 6px; padding: 3px 12px; font-size: 12px; color: var(--dim); }
  .tabs button.on { background: var(--raise); color: var(--text); }
  .dots { display: flex; gap: 6px; margin: 4px 0 6px; }
  .dots span { width: 28px; height: 3px; border-radius: 2px; background: var(--line); }
  .dots span.on { background: var(--signal); }
  label { display: block; margin-bottom: 10px; color: var(--dim); font-size: 12px; }
  label.inline { display: flex; align-items: center; gap: 8px; color: var(--text); font-size: 13px; margin-bottom: 8px; }
  label.inline input { width: auto; margin: 0; }
  .sub { margin-left: 24px; }
  input:not([type="checkbox"]):not([type="radio"]) { display: block; width: 100%; margin-top: 4px; padding: 6px 8px; background: var(--ink); border: 1px solid var(--line); border-radius: 6px; color: var(--text); }
  .pick { display: flex; gap: 8px; }
  .x { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 4px 12px; font-size: 12px; }
  .x:hover { border-color: var(--dim); }
  .bar { height: 8px; background: var(--line); border-radius: 4px; overflow: hidden; margin: 10px 0; }
  .bar div { height: 100%; background: var(--signal); transition: width 0.2s; }
  .bar div.indet { width: 40% !important; animation: slide 1.2s ease-in-out infinite alternate; }
  footer { display: flex; align-items: center; gap: 10px; margin-top: 16px; }
  .sp { flex: 1; }
  .go { background: var(--signal); border: none; border-radius: 8px; padding: 6px 20px; color: #1a1204; font-weight: 600; }
  .go:disabled { opacity: 0.4; }
  .go.danger { background: var(--stop); color: #1a0508; }
  .close { position: absolute; top: 14px; right: 14px; display: none; }
  @keyframes slide { from { margin-left: 0; } to { margin-left: 60%; } }
</style>
