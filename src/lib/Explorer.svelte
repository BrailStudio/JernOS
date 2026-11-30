<script lang="ts">
  import { untrack } from "svelte";
  import { api, type FsEntry } from "./api";

  let {
    workspace,
    refreshKey = 0,
    onOpen,
    onDeleted,
  }: {
    workspace: string;
    refreshKey?: number;
    onOpen: (path: string) => void;
    onDeleted?: (path: string) => void;
  } = $props();

  type Row = { path: string; name: string; is_dir: boolean; depth: number };

  let children = $state<Record<string, FsEntry[]>>({});
  let expanded = $state<Record<string, boolean>>({});
  let selected = $state("");
  let selectedIsDir = $state(true);
  let creating = $state<{ dir: boolean } | null>(null);
  let newName = $state("");
  let armed = $state(false); // second click confirms delete
  let error = $state("");

  const join = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);

  async function load(dir: string) {
    try {
      children[dir] = await api.fsList(dir);
      error = "";
    } catch (e) {
      error = String(e);
    }
  }

  async function refreshAll() {
    const open = Object.keys(expanded).filter((k) => expanded[k]);
    children = {};
    await load("");
    for (const d of open) await load(d);
  }

  $effect(() => {
    workspace;
    refreshKey;
    untrack(() => {
      if (workspace) refreshAll();
    });
  });

  const rows = $derived.by(() => {
    const out: Row[] = [];
    const walk = (dir: string, depth: number) => {
      for (const e of children[dir] ?? []) {
        const path = join(dir, e.name);
        out.push({ path, name: e.name, is_dir: e.is_dir, depth });
        if (e.is_dir && expanded[path]) walk(path, depth + 1);
      }
    };
    walk("", 0);
    return out;
  });

  async function click(r: Row) {
    selected = r.path;
    selectedIsDir = r.is_dir;
    armed = false;
    if (r.is_dir) {
      expanded[r.path] = !expanded[r.path];
      if (expanded[r.path] && !children[r.path]) await load(r.path);
    } else {
      onOpen(r.path);
    }
  }

  // folder where a new item goes: the selected folder, or the selected file's folder
  const targetDir = () =>
    !selected ? "" : selectedIsDir ? selected : selected.split("/").slice(0, -1).join("/");

  function startCreate(dir: boolean) {
    creating = { dir };
    newName = "";
  }

  async function finishCreate() {
    if (!creating || !newName.trim()) {
      creating = null;
      return;
    }
    const parent = targetDir();
    const path = join(parent, newName.trim());
    try {
      await api.fsCreate(path, creating.dir);
      if (parent) expanded[parent] = true;
      creating = null;
      await refreshAll();
      if (!creating && !path.endsWith("/")) {
        // open new files straight away
        const wasDir = rows.find((r) => r.path === path)?.is_dir;
        if (!wasDir) onOpen(path);
      }
    } catch (e) {
      error = String(e);
      creating = null;
    }
  }

  async function remove() {
    if (!selected) return;
    if (!armed) {
      armed = true;
      return;
    }
    try {
      await api.fsTrash(selected);
      onDeleted?.(selected);
      selected = "";
      armed = false;
      await refreshAll();
    } catch (e) {
      error = String(e);
      armed = false;
    }
  }
</script>

<div class="ex">
  <div class="tools">
    <button onclick={() => startCreate(false)} title="New file">New file</button>
    <button onclick={() => startCreate(true)} title="New folder">New folder</button>
    <button onclick={refreshAll} title="Refresh">Refresh</button>
    {#if selected}
      <button class="del" class:armed onclick={remove}>{armed ? "Confirm delete" : "Delete"}</button>
    {/if}
  </div>

  {#if creating}
    <div class="new">
      <input
        placeholder={creating.dir ? "folder name" : "file name"}
        bind:value={newName}
        onkeydown={(e) => {
          if (e.key === "Enter") finishCreate();
          if (e.key === "Escape") creating = null;
        }}
        aria-label="New name"
      />
      <span class="hint">in {targetDir() || "project root"}</span>
    </div>
  {/if}

  {#if error}<div class="err">{error}</div>{/if}

  <div class="list" role="tree">
    {#each rows as r (r.path)}
      <button
        class="row"
        class:sel={r.path === selected}
        style:padding-left="{8 + r.depth * 14}px"
        onclick={() => click(r)}
        role="treeitem"
        aria-selected={r.path === selected}
        aria-expanded={r.is_dir ? !!expanded[r.path] : undefined}
      >
        <span class="chev">{r.is_dir ? (expanded[r.path] ? "▾" : "▸") : ""}</span>
        <span class="name" class:dir={r.is_dir}>{r.name}</span>
      </button>
    {/each}
    {#if rows.length === 0 && !error}
      <div class="hint pad">This folder is empty.</div>
    {/if}
  </div>
</div>

<style>
  .ex { display: flex; flex-direction: column; height: 100%; min-height: 0; background: var(--panel); border-right: 1px solid var(--line); }
  .tools { display: flex; flex-wrap: wrap; gap: 4px; padding: 6px; border-bottom: 1px solid var(--line); }
  .tools button { background: transparent; border: 1px solid var(--line); border-radius: 5px; padding: 1px 7px; font-size: 11px; color: var(--dim); }
  .tools button:hover { color: var(--text); border-color: var(--dim); }
  .del.armed { color: var(--stop); border-color: var(--stop); }
  .new { padding: 6px; border-bottom: 1px solid var(--line); }
  .new input { width: 100%; background: var(--ink); border: 1px solid var(--signal); border-radius: 5px; padding: 3px 6px; }
  .hint { color: var(--dim); font-size: 11px; }
  .pad { padding: 10px; }
  .err { color: var(--stop); font-size: 12px; padding: 6px 8px; }
  .list { overflow: auto; flex: 1; min-height: 0; padding: 4px 0; }
  .row { display: flex; align-items: center; gap: 4px; width: 100%; text-align: left; background: transparent; border: none; padding: 2px 8px; font-size: 12.5px; white-space: nowrap; }
  .row:hover { background: var(--raise); }
  .row.sel { background: var(--raise); box-shadow: inset 2px 0 0 var(--signal); }
  .chev { width: 10px; color: var(--dim); font-size: 10px; }
  .name.dir { color: var(--you); }
</style>
