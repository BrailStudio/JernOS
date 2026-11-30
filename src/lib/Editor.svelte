<script lang="ts">
  import { onDestroy } from "svelte";
  import { EditorView } from "@codemirror/view";
  import { EditorState } from "@codemirror/state";
  import { api } from "./api";
  import { makeState } from "./editor";

  type Tab = { path: string; dirty: boolean; changed: boolean };

  let {
    onSaved,
    aiEnabled = false,
    isBusy = () => false,
    onAskConflict,
  }: {
    onSaved?: () => void;
    aiEnabled?: boolean; // grey "ghost" suggestions while you type
    isBusy?: () => boolean; // true while the assistant is working (no suggestions then)
    onAskConflict?: (path: string, idx: number) => void;
  } = $props();

  const AI_SYSTEM =
    "You are a code completion engine inside an editor. You are given the file name and the code with the marker <<<CURSOR>>> where the cursor is. " +
    "Reply with ONLY the text to insert at the cursor: finish the current line, or at most 3 short lines. " +
    "No explanation, no markdown fences, and do not repeat code that is already before the cursor. If nothing sensible fits, reply with nothing.";

  let tabs = $state<Tab[]>([]);
  let active = $state("");
  let error = $state("");
  let pendingClose = $state("");
  let host = $state<HTMLDivElement>();

  let view: EditorView | null = null;
  const states = new Map<string, EditorState>(); // saved editor state of each tab
  const MAX_TABS = 8; // keeps memory low

  const base = (p: string) => p.split("/").pop() ?? p;
  const norm = (p: string) => p.replace(/\\/g, "/").replace(/^\.?\//, "");

  function ensureView(state: EditorState) {
    if (!view && host) view = new EditorView({ parent: host, state });
    return view!;
  }

  function stash() {
    if (view && active) states.set(active, view.state);
  }

  function show(path: string) {
    const st = states.get(path);
    if (!st) return;
    stash();
    active = path;
    ensureView(st).setState(st);
    view!.focus();
  }

  const dirtyMarker = (path: string) => () => {
    const t = tabs.find((x) => x.path === path);
    if (t && !t.dirty) t.dirty = true;
  };

  async function build(path: string, doc: string) {
    return makeState(doc, path, dirtyMarker(path), () => save(path), {
      ai: {
        enabled: () => aiEnabled && !isBusy(),
        fetch: ({ path: p, before, after }) =>
          api.askOnce(AI_SYSTEM, `File: ${p}\n\n${before}<<<CURSOR>>>${after}`),
      },
      onAskConflict: (idx) => onAskConflict?.(path, idx),
    });
  }

  export async function openFile(raw: string) {
    const path = norm(raw);
    error = "";
    if (tabs.some((t) => t.path === path)) return show(path);
    try {
      const doc = await api.fsRead(path);
      states.set(path, await build(path, doc));
      tabs.push({ path, dirty: false, changed: false });
      // too many tabs: close the oldest one that has no unsaved changes
      while (tabs.length > MAX_TABS) {
        const old = tabs.find((t) => !t.dirty && t.path !== path);
        if (!old) break;
        removeTab(old.path);
      }
      show(path);
    } catch (e) {
      error = String(e);
    }
  }

  async function save(path = active) {
    if (!path) return;
    const st = path === active && view ? view.state : states.get(path);
    if (!st) return;
    try {
      await api.fsWrite(path, st.doc.toString());
      const t = tabs.find((x) => x.path === path);
      if (t) {
        t.dirty = false;
        t.changed = false;
      }
      error = "";
      onSaved?.();
    } catch (e) {
      error = String(e);
    }
  }

  function removeTab(path: string) {
    const i = tabs.findIndex((t) => t.path === path);
    if (i < 0) return;
    tabs.splice(i, 1);
    states.delete(path);
    if (active === path) {
      active = "";
      const next = tabs[Math.max(0, i - 1)];
      if (next) show(next.path);
      else if (view) view.setState(EditorState.create({ doc: "" }));
    }
  }

  function close(path: string) {
    const t = tabs.find((x) => x.path === path);
    if (t?.dirty) pendingClose = path;
    else removeTab(path);
  }

  /** Called when the assistant changed a file on disk. */
  export async function reloadFile(raw: string) {
    const path = norm(raw);
    const t = tabs.find((x) => x.path === path);
    if (!t) return;
    if (t.dirty) {
      t.changed = true;
      return;
    }
    await forceReload(path);
  }

  async function forceReload(path: string) {
    try {
      const doc = await api.fsRead(path);
      const st = await build(path, doc);
      states.set(path, st);
      if (path === active && view) view.setState(st);
      const t = tabs.find((x) => x.path === path);
      if (t) {
        t.dirty = false;
        t.changed = false;
      }
    } catch (e) {
      error = String(e);
    }
  }

  /** What the assistant should know about: the open file and any selected text. */
  export function getContext(): { path: string; selection: string } {
    if (!view || !active) return { path: "", selection: "" };
    const r = view.state.selection.main;
    const sel = r.empty ? "" : view.state.sliceDoc(r.from, r.to).slice(0, 2000);
    return { path: active, selection: sel };
  }

  const activeTab = $derived(tabs.find((t) => t.path === active));

  onDestroy(() => view?.destroy());
</script>

<div class="editor">
  <div class="tabs" role="tablist">
    {#each tabs as t (t.path)}
      <div class="tab" class:on={t.path === active}>
        <button class="tl" role="tab" aria-selected={t.path === active} onclick={() => show(t.path)} title={t.path}>
          {base(t.path)}{t.dirty ? " •" : ""}
        </button>
        <button class="tx" aria-label="Close {base(t.path)}" onclick={() => close(t.path)}>×</button>
      </div>
    {/each}
    {#if activeTab}
      <button class="savebtn" onclick={() => save()} disabled={!activeTab.dirty}>Save</button>
    {/if}
  </div>

  {#if pendingClose}
    <div class="bar">
      <span>Unsaved changes in {base(pendingClose)}.</span>
      <button onclick={async () => { await save(pendingClose); removeTab(pendingClose); pendingClose = ""; }}>Save and close</button>
      <button onclick={() => { removeTab(pendingClose); pendingClose = ""; }}>Discard</button>
      <button onclick={() => (pendingClose = "")}>Cancel</button>
    </div>
  {/if}

  {#if activeTab?.changed}
    <div class="bar">
      <span>The assistant changed {base(activeTab.path)} on disk.</span>
      <button onclick={() => forceReload(activeTab!.path)}>Reload</button>
      <button onclick={() => { activeTab!.changed = false; }}>Keep mine</button>
    </div>
  {/if}

  {#if error}<div class="bar err">{error}</div>{/if}

  <div class="cm" bind:this={host} hidden={tabs.length === 0}></div>
  {#if tabs.length === 0}
    <div class="blank">
      <p>Open a file from the explorer, or ask the assistant to create one.</p>
      <p class="hint">Ctrl+S saves. Ctrl+F searches.</p>
    </div>
  {/if}
</div>

<style>
  .editor { display: flex; flex-direction: column; min-width: 0; min-height: 0; height: 100%; background: var(--ink); }
  .tabs { display: flex; align-items: stretch; overflow-x: auto; border-bottom: 1px solid var(--line); background: var(--panel); flex-shrink: 0; }
  .tab { display: flex; align-items: center; border-right: 1px solid var(--line); }
  .tab.on { background: var(--ink); box-shadow: inset 0 -2px 0 var(--signal); }
  .tl { background: transparent; border: none; padding: 7px 4px 7px 12px; font-size: 12px; white-space: nowrap; color: var(--dim); }
  .tab.on .tl { color: var(--text); }
  .tx { background: transparent; border: none; color: var(--dim); padding: 4px 8px; }
  .tx:hover { color: var(--stop); }
  .savebtn { margin-left: auto; background: transparent; border: none; color: var(--signal); font-size: 12px; padding: 0 12px; }
  .savebtn:disabled { color: var(--dim); }
  .bar { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; padding: 6px 12px; background: var(--raise); border-bottom: 1px solid var(--line); font-size: 12px; }
  .bar button { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 2px 10px; font-size: 12px; }
  .bar button:hover { border-color: var(--signal); }
  .bar.err { color: var(--stop); }
  .cm { flex: 1; min-height: 0; overflow: hidden; }
  .cm :global(.cm-editor) { height: 100%; }
  .blank { margin: auto; text-align: center; color: var(--dim); padding: 20px; }
  .hint { font-size: 12px; }
</style>
