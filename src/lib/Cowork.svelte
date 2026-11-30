<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api } from "./api";
  import { code, chat } from "./session.svelte";
  import Explorer from "./Explorer.svelte";
  import Editor from "./Editor.svelte";
  import MessageList from "./MessageList.svelte";
  import ModelPicker from "./ModelPicker.svelte";
  import Terminal from "./Terminal.svelte";
  import GitPanel from "./GitPanel.svelte";
  import DiffView from "./DiffView.svelte";

  let { workspace, onWorkspace }: { workspace: string; onWorkspace: (p: string) => void } = $props();

  type EditorApi = {
    openFile: (p: string) => Promise<void>;
    reloadFile: (p: string) => Promise<void>;
    getContext: () => { path: string; selection: string };
  };
  let editor = $state<EditorApi>();

  let showExplorer = $state(true);
  let showAssistant = $state(true);
  let showOutput = $state(false);
  let refreshKey = $state(0);
  let input = $state("");
  let includeFile = $state(true);
  let cmd = $state("");
  let out = $state("");
  let running = $state(false);
  let note = $state("");
  let panelTab = $state<"terminal" | "output">("terminal");
  let tall = $state(false);
  let aiOn = $state(localStorage.getItem("jern.ai") === "1");
  let leftTab = $state<"files" | "changes">("files");
  let changeCount = $state(0);
  let diff = $state<{ path: string; staged: boolean; untracked: boolean } | null>(null);
  let shell = $state("cmd");
  let terminal = $state<{ restart: () => Promise<void>; recentText: (n?: number) => string }>();

  const norm = (p: string) => p.replace(/\\/g, "/").replace(/^\.?\//, "");
  const folderName = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;

  // When the assistant changes files, refresh the explorer and any open tab.
  code.onTool = (name, args, ok) => {
    if (!ok) return;
    const path = (args as { path?: string } | null)?.path;
    if ((name === "code_write" || name === "code_edit") && path) {
      refreshKey++;
      editor?.reloadFile(norm(path));
    } else if (name === "code_run") {
      refreshKey++;
    }
  };

  function toggleAi() {
    aiOn = !aiOn;
    try { localStorage.setItem("jern.ai", aiOn ? "1" : "0"); } catch { /* storage unavailable */ }
  }

  function askConflict(path: string, idx: number) {
    showAssistant = true;
    send(
      `There is a merge conflict in ${path} (conflict number ${idx + 1} from the top). Read the file, work out what each side was trying to do, and resolve it keeping the intent of both sides where possible. Remove all conflict markers, then briefly say what you decided.`,
      `Help me resolve the merge conflict in ${path}`,
    );
  }

  async function chooseFolder() {
    const dir = await open({ directory: true, multiple: false, title: "Choose your project folder" });
    if (typeof dir === "string") onWorkspace(dir);
  }

  async function send(text = input, display?: string) {
    const t = text.trim();
    if (!t || code.busy) return;
    input = "";
    const ctx = includeFile ? editor?.getContext() : null;
    let full = t;
    if (ctx?.path) {
      full = `[Open file: ${ctx.path}]\n`;
      if (ctx.selection) full += `[Selected text]\n${ctx.selection}\n[End of selection]\n`;
      full += t;
    }
    await code.send(full, display ?? t);
  }

  // Send the last lines of the terminal to the assistant.
  async function askAboutTerminal() {
    const t = terminal?.recentText(60) ?? "";
    if (!t) return;
    showAssistant = true;
    await send(
      `Here is the latest output from my terminal:\n${t}\n\nExplain any error and fix it in the project if you can.`,
      "Explain and fix what my terminal just showed",
    );
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  }

  async function runCmd() {
    const c = cmd.trim();
    if (!c || running) return;
    running = true;
    cmd = "";
    out += `$ ${c}\n`;
    try {
      out += (await api.runCommand(c)) + "\n\n";
      refreshKey++;
    } catch (e) {
      out += String(e) + "\n\n";
    }
    running = false;
  }

  async function vscode() {
    note = "";
    try { await api.openVscode(); } catch (e) { note = String(e); }
  }

  const examples = [
    "Explain what this project does",
    "Find and fix bugs in the open file",
    "Add a README with setup steps",
  ];
</script>

{#if !workspace}
  <div class="start">
    <h1>Open a project</h1>
    <p>Cowork is a light code editor with an assistant next to it. Choose the folder you want to work in.</p>
    <button class="go" onclick={chooseFolder}>Choose project folder</button>
    <p class="hint">The assistant can only read and change files inside this folder, and it asks before every change.</p>
  </div>
{:else}
  <div class="cowork" class:noex={!showExplorer} class:noas={!showAssistant} class:noout={!showOutput} style:--outh={tall ? "340px" : "190px"} style:--exw={leftTab === "changes" ? "290px" : "210px"}>
    <div class="bar">
      <button class="folder" onclick={chooseFolder} title={workspace}>{folderName(workspace)}</button>
      <button class:on={showExplorer} onclick={() => (showExplorer = !showExplorer)}>Files</button>
      <button class:on={showAssistant} onclick={() => (showAssistant = !showAssistant)}>Assistant</button>
      <button class:on={showOutput} onclick={() => (showOutput = !showOutput)}>Terminal</button>
      <button class:on={aiOn} onclick={toggleAi} aria-pressed={aiOn} title="Grey suggestions while you type. Tab accepts. Sends the code around your cursor to your AI model, so it is off until you turn it on.">AI suggestions</button>
      <span class="sp"></span>
      {#if note}<span class="note">{note}</span>{/if}
      <button onclick={vscode} title="Open this folder in VS Code if you have it installed">Open in VS Code</button>
    </div>

    <aside class="ex">
      <div class="ltabs" role="tablist">
        <button role="tab" aria-selected={leftTab === "files"} class:on={leftTab === "files"} onclick={() => (leftTab = "files")}>Files</button>
        <button role="tab" aria-selected={leftTab === "changes"} class:on={leftTab === "changes"} onclick={() => (leftTab = "changes")}>
          Changes{changeCount ? ` (${changeCount})` : ""}
        </button>
      </div>
      <div class="lbody" hidden={leftTab !== "files"}>
        <Explorer
          {workspace}
          {refreshKey}
          onOpen={(p) => { diff = null; editor?.openFile(p); }}
          onDeleted={(p) => editor?.reloadFile(p)}
        />
      </div>
      <div class="lbody" hidden={leftTab !== "changes"}>
        <GitPanel
          {workspace}
          {refreshKey}
          active={true}
          onCount={(n) => (changeCount = n)}
          onDiff={(d) => (diff = d)}
          onOpenFile={(p) => { diff = null; editor?.openFile(p); }}
        />
      </div>
    </aside>

    <section class="ed">
      <div class="edwrap" hidden={!!diff}>
        <Editor
          bind:this={editor}
          onSaved={() => refreshKey++}
          aiEnabled={aiOn}
          isBusy={() => code.busy || chat.busy}
          onAskConflict={askConflict}
        />
      </div>
      {#if diff}
        <DiffView
          path={diff.path}
          staged={diff.staged}
          untracked={diff.untracked}
          onClose={() => (diff = null)}
          onOpenFile={(p) => { diff = null; editor?.openFile(p); }}
        />
      {/if}
    </section>

    <aside class="as">
      <div class="aschat">
        <MessageList
          session={code}
          title="Code with me"
          hint="Ask me to explain, fix, write or test code. I read the files first and ask before changing anything."
          {examples}
          onExample={(t) => send(t)}
        />
      </div>
      <form class="composer" onsubmit={(e) => { e.preventDefault(); send(); }}>
        <textarea
          rows="2"
          placeholder="Ask about your code"
          bind:value={input}
          onkeydown={onKey}
          aria-label="Message to the coding assistant"
        ></textarea>
        <div class="crow">
          <label class="inc"><input type="checkbox" bind:checked={includeFile} /> Include open file</label>
          <ModelPicker />
          <button type="button" class="ghost" onclick={() => code.clear()} disabled={code.busy}>Clear</button>
          {#if code.busy}
            <button type="button" class="sendbtn stop" onclick={() => api.stop()}>Stop</button>
          {:else}
            <button type="submit" class="sendbtn" disabled={!input.trim()}>Send</button>
          {/if}
        </div>
      </form>
    </aside>

    <section class="out">
      <div class="ptabs">
        <button class:on={panelTab === "terminal"} onclick={() => (panelTab = "terminal")}>Terminal</button>
        <button class:on={panelTab === "output"} onclick={() => (panelTab = "output")}>Run a command</button>
        <span class="sp"></span>
        {#if panelTab === "terminal"}
          <select bind:value={shell} aria-label="Shell" title="cmd uses much less memory than PowerShell">
            <option value="cmd">cmd (light)</option>
            <option value="powershell">PowerShell</option>
          </select>
          <button onclick={askAboutTerminal} title="Send the last lines of the terminal to the assistant">Ask the assistant about this</button>
          <button onclick={() => terminal?.restart()}>Restart</button>
        {/if}
        <button onclick={() => (tall = !tall)}>{tall ? "Shorter" : "Taller"}</button>
      </div>

      <div class="pbody" hidden={panelTab !== "terminal"}>
        <Terminal bind:this={terminal} {workspace} {shell} active={showOutput && panelTab === "terminal"} />
      </div>

      <div class="pbody col" hidden={panelTab !== "output"}>
        <pre>{out || "Run one command in your project folder, for example: npm test. The Terminal tab is for interactive work."}</pre>
        <form class="cmdrow" onsubmit={(e) => { e.preventDefault(); runCmd(); }}>
          <span class="prompt">$</span>
          <input bind:value={cmd} placeholder="command" aria-label="Command" disabled={running} />
          <button type="submit" disabled={running || !cmd.trim()}>{running ? "Running" : "Run"}</button>
          <button type="button" onclick={() => (out = "")}>Clear</button>
        </form>
      </div>
    </section>
  </div>
{/if}

<style>
  .start { margin: auto; text-align: center; padding: 30px; max-width: 460px; }
  .start h1 { margin: 0 0 8px; font-size: 22px; font-weight: 600; }
  .start p { color: var(--dim); }
  .go { background: var(--signal); border: none; border-radius: 8px; padding: 9px 20px; color: #1a1204; font-weight: 600; margin: 8px 0 14px; }
  .hint { font-size: 12px; }

  .cowork {
    display: grid; height: 100%; min-height: 0;
    grid-template-columns: var(--exw, 210px) minmax(0, 1fr) 340px;
    grid-template-rows: auto minmax(0, 1fr) var(--outh, 190px);
    grid-template-areas: "bar bar bar" "ex ed as" "out out out";
  }
  .cowork.noex { grid-template-columns: 0 minmax(0, 1fr) 340px; }
  .cowork.noas { grid-template-columns: var(--exw, 210px) minmax(0, 1fr) 0; }
  .cowork.noex.noas { grid-template-columns: 0 minmax(0, 1fr) 0; }
  .cowork.noout { grid-template-rows: auto minmax(0, 1fr) 0; }
  .cowork.noex .ex, .cowork.noas .as, .cowork.noout .out { display: none; }

  .bar { grid-area: bar; display: flex; align-items: center; gap: 6px; padding: 5px 10px; border-bottom: 1px solid var(--line); background: var(--panel); }
  .bar button { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 2px 10px; font-size: 12px; color: var(--dim); }
  .bar button:hover { color: var(--text); border-color: var(--dim); }
  .bar button.on { color: var(--text); background: var(--raise); }
  .bar .folder { color: var(--you); font-weight: 600; }
  .sp { flex: 1; }
  .note { color: var(--stop); font-size: 12px; }

  .ex { grid-area: ex; min-height: 0; overflow: hidden; display: flex; flex-direction: column; background: var(--panel); border-right: 1px solid var(--line); }
  .ltabs { display: flex; gap: 2px; padding: 4px 6px 0; border-bottom: 1px solid var(--line); flex-shrink: 0; }
  .ltabs button { background: transparent; border: none; border-bottom: 2px solid transparent; padding: 3px 10px; font-size: 12px; color: var(--dim); }
  .ltabs button.on { color: var(--text); border-bottom-color: var(--signal); }
  .lbody { flex: 1; min-height: 0; }
  .lbody[hidden] { display: none; }
  .edwrap { height: 100%; }
  .edwrap[hidden] { display: none; }
  .ed { grid-area: ed; min-width: 0; min-height: 0; overflow: hidden; }
  .as { grid-area: as; display: flex; flex-direction: column; min-height: 0; border-left: 1px solid var(--line); background: var(--ink); }
  .aschat { flex: 1; min-height: 0; }
  .composer { padding: 8px 10px 10px; border-top: 1px solid var(--line); }
  textarea { width: 100%; resize: none; background: var(--panel); border: 1px solid var(--line); border-radius: 8px; padding: 7px 10px; }
  textarea:focus { border-color: var(--dim); outline: none; }
  .crow { display: flex; align-items: center; gap: 8px; margin-top: 6px; flex-wrap: wrap; }
  .inc { display: inline-flex; align-items: center; gap: 5px; color: var(--dim); font-size: 12px; margin-right: auto; }
  .ghost { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 2px 9px; font-size: 12px; }
  .sendbtn.stop { background: var(--stop); color: #1a0508; }
  .sendbtn { background: var(--signal); border: none; border-radius: 7px; padding: 4px 14px; color: #1a1204; font-weight: 600; }

  .out { grid-area: out; display: flex; flex-direction: column; min-height: 0; border-top: 1px solid var(--line); background: var(--panel); }
  .ptabs { display: flex; align-items: center; gap: 6px; padding: 3px 8px; border-bottom: 1px solid var(--line); flex-shrink: 0; }
  .ptabs button, .ptabs select { background: transparent; border: 1px solid transparent; border-radius: 6px; padding: 1px 9px; font-size: 12px; color: var(--dim); }
  .ptabs select { border-color: var(--line); }
  .ptabs button:hover { color: var(--text); }
  .ptabs button.on { color: var(--text); background: var(--raise); border-color: var(--line); }
  .pbody { flex: 1; min-height: 0; }
  .pbody[hidden] { display: none; }
  .pbody.col { display: flex; flex-direction: column; }
  .out pre { flex: 1; margin: 0; padding: 8px 12px; overflow: auto; font-family: var(--mono); font-size: 12px; white-space: pre-wrap; word-break: break-word; color: var(--dim); }
  .cmdrow { display: flex; align-items: center; gap: 8px; padding: 6px 10px; border-top: 1px solid var(--line); }
  .cmdrow input { flex: 1; background: var(--ink); border: 1px solid var(--line); border-radius: 6px; padding: 3px 8px; font-family: var(--mono); font-size: 12px; }
  .cmdrow button { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 2px 10px; font-size: 12px; }
  .prompt { color: var(--signal); font-family: var(--mono); }
</style>
