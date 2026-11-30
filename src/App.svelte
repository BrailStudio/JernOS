<script lang="ts">
  import { onMount, tick } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { api, type AgentEvent, type Approval, type UpdateInfo } from "./lib/api";
  import { chat, code, currentRun } from "./lib/session.svelte";
  import { loadPrefs, stopSpeaking, type VoicePrefs } from "./lib/voice";
  import MemBar from "./lib/MemBar.svelte";
  import Chat from "./lib/Chat.svelte";
  import Cowork from "./lib/Cowork.svelte";
  import ApprovalSheet from "./lib/ApprovalSheet.svelte";
  import SettingsDrawer from "./lib/SettingsDrawer.svelte";
  import SetupWizard from "./lib/SetupWizard.svelte";

  let tab = $state<"chat" | "cowork">("chat");
  let coworkOpened = $state(false); // the editor is only created the first time it is needed
  let prefs = $state<VoicePrefs>(loadPrefs());
  let approvals = $state<Approval[]>([]);
  let showSettings = $state(false);
  let showWizard = $state(false);
  let firstRun = $state(false);
  let workspace = $state("");
  let updateInfo = $state<UpdateInfo | null>(null);
  let updateBusy = $state(false);
  let updateMsg = $state("");
  let chatView = $state<{ toggleMic: () => Promise<void> }>();
  const autoAllow = new Set<string>();

  const anyBusy = $derived(chat.busy || code.busy);

  async function refreshSettings() {
    try {
      const s = await api.getSettings();
      workspace = s.workspace;
      return s;
    } catch {
      return null;
    }
  }

  function open(t: "chat" | "cowork") {
    tab = t;
    if (t === "cowork") coworkOpened = true;
  }

  async function setWorkspace(p: string) {
    const s = await api.getSettings();
    s.workspace = p;
    await api.saveSettings(s);
    workspace = p;
  }

  onMount(() => {
    refreshSettings().then((s) => {
      if (s && !s.setup_done) {
        firstRun = true;
        showWizard = true;
      }
      // once a day, if switched on in Settings > Updates
      if (s?.update_check && s.update_repo) {
        const last = Number(localStorage.getItem("jern.upd") ?? 0);
        if (Date.now() - last > 24 * 3600 * 1000) {
          localStorage.setItem("jern.upd", String(Date.now()));
          api.updateCheck().then((u) => { if (u.newer) updateInfo = u; }).catch(() => {});
        }
      }
    });
    const subs = [
      listen<AgentEvent>("agent-event", (e) => currentRun()?.handle(e.payload)),
      listen<Approval>("approval-request", (e) => {
        const r = e.payload;
        if (autoAllow.has(r.tool)) api.resolve(r.id, true);
        else approvals.push(r);
      }),
      // Ctrl+Alt+X: emergency stop
      listen("stop-all", () => {
        stopSpeaking();
        approvals.length = 0;
      }),
      // Ctrl+Alt+Space: always talk in Chat
      listen("talk-toggle", async () => {
        open("chat");
        await tick();
        chatView?.toggleMic();
      }),
    ];
    return () => subs.forEach((p) => p.then((un) => un()));
  });

  function answer(allow: boolean) {
    const r = approvals.shift();
    if (r) api.resolve(r.id, allow);
  }

  // "Allow for this chat": stop asking about this tool (file edits count as one) until New chat.
  function always() {
    const tool = approvals[0]?.tool;
    if (tool === "code_write" || tool === "code_edit") {
      autoAllow.add("code_write");
      autoAllow.add("code_edit");
    } else if (tool) {
      autoAllow.add(tool);
    }
    answer(true);
    for (const r of [...approvals]) {
      if (autoAllow.has(r.tool)) {
        api.resolve(r.id, true);
        approvals.splice(approvals.indexOf(r), 1);
      }
    }
  }

  async function installUpdate() {
    if (!updateInfo?.asset_url) return;
    updateBusy = true;
    updateMsg = "Downloading. Jern OS will close when the installer starts.";
    try {
      await api.updateInstall(updateInfo.asset_url);
    } catch (e) {
      updateMsg = String(e);
      updateBusy = false;
    }
  }

  async function newChat() {
    autoAllow.clear();
    if (tab === "cowork") await code.clear();
    else await chat.clear();
  }
</script>

<main>
  <div class="top">
  <header>
    <span class="brand">Jern OS</span>
    <div class="seg" role="tablist" aria-label="Space">
      <button role="tab" aria-selected={tab === "chat"} class:on={tab === "chat"} onclick={() => open("chat")}>Chat</button>
      <button role="tab" aria-selected={tab === "cowork"} class:on={tab === "cowork"} onclick={() => open("cowork")}>Cowork</button>
    </div>
    <MemBar />
    <button class="ghost" onclick={newChat} disabled={anyBusy}>New chat</button>
    <button class="ghost" onclick={() => (showSettings = true)}>Settings</button>
  </header>
  {#if updateInfo}
    <div class="upd" role="status">
      <span>Version {updateInfo.latest} is available (you have {updateInfo.current}). {updateMsg}</span>
      {#if updateInfo.asset_url}<button onclick={installUpdate} disabled={updateBusy}>Download and install</button>{/if}
      <a href={updateInfo.page} target="_blank" rel="noreferrer">What changed</a>
      <button onclick={() => (updateInfo = null)} disabled={updateBusy}>Later</button>
    </div>
  {/if}
  </div>

  <div class="space" hidden={tab !== "chat"}>
    <Chat bind:this={chatView} bind:prefs pendingApprovals={approvals.length} onWoke={() => open("chat")} />
  </div>
  {#if coworkOpened}
    <div class="space" hidden={tab !== "cowork"}>
      <Cowork {workspace} onWorkspace={setWorkspace} />
    </div>
  {/if}

  {#if approvals.length > 0}
    <ApprovalSheet req={approvals[0]} onAnswer={answer} onAlways={always} />
  {/if}
  {#if showSettings}
    <SettingsDrawer
      bind:prefs
      onClose={() => (showSettings = false)}
      onSaved={refreshSettings}
      onWizard={() => { showSettings = false; firstRun = false; showWizard = true; }}
    />
  {/if}
  {#if showWizard}
    <SetupWizard {firstRun} onClose={() => (showWizard = false)} onDone={refreshSettings} />
  {/if}
</main>

<style>
  main { display: grid; grid-template-rows: auto minmax(0, 1fr); height: 100%; }
  .upd { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; padding: 6px 16px; background: rgba(255, 181, 71, 0.12); border-bottom: 1px solid var(--line); font-size: 12px; }
  .upd span { flex: 1; color: var(--signal); }
  .upd button { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 1px 10px; font-size: 12px; }
  .upd a { color: var(--you); }
  header { display: flex; align-items: center; gap: 12px; padding: 10px 16px; border-bottom: 1px solid var(--line); flex-wrap: wrap; }
  .brand { font-weight: 700; letter-spacing: 0.02em; }
  .seg { display: flex; background: var(--ink); border: 1px solid var(--line); border-radius: 10px; padding: 3px; }
  .seg button { background: transparent; border: none; border-radius: 7px; padding: 4px 16px; color: var(--dim); font-weight: 500; }
  .seg button.on { background: var(--raise); color: var(--text); box-shadow: 0 0 0 1px var(--line); }
  .ghost { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 3px 10px; font-size: 12px; }
  .ghost:hover:not(:disabled) { border-color: var(--dim); }
  .space { min-height: 0; height: 100%; }
  .space[hidden] { display: none; }
</style>
