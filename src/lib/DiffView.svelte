<script lang="ts">
  import { api } from "./api";
  import { parseUnified, toSplit, MAX_ROWS, type URow, type SRow } from "./diff";

  let {
    path,
    staged,
    untracked,
    onClose,
    onOpenFile,
  }: {
    path: string;
    staged: boolean;
    untracked: boolean;
    onClose: () => void;
    onOpenFile: (p: string) => void;
  } = $props();

  let mode = $state<"split" | "unified">("split");
  let unified = $state<URow[]>([]);
  let loading = $state(true);
  let error = $state("");

  $effect(() => {
    const p = path, st = staged, un = untracked;
    loading = true;
    error = "";
    api
      .git("diff", { path: p, staged: st, untracked: un })
      .then((r) => (unified = parseUnified(String(r.diff ?? ""))))
      .catch((e) => (error = String(e)))
      .finally(() => (loading = false));
  });

  const split = $derived<SRow[]>(toSplit(unified));
  const adds = $derived(unified.filter((r) => r.kind === "add").length);
  const dels = $derived(unified.filter((r) => r.kind === "del").length);
</script>

<div class="dv">
  <div class="head">
    <span class="p" title={path}>{path}</span>
    <span class="tag">{untracked ? "new file" : staged ? "staged" : "not staged"}</span>
    <span class="plus">+{adds}</span>
    <span class="minus">-{dels}</span>
    <span class="sp"></span>
    <div class="seg" role="group" aria-label="Diff layout">
      <button class:on={mode === "split"} onclick={() => (mode = "split")}>Side by side</button>
      <button class:on={mode === "unified"} onclick={() => (mode = "unified")}>Unified</button>
    </div>
    <button class="b" onclick={() => onOpenFile(path)}>Open file</button>
    <button class="b" onclick={onClose}>Close</button>
  </div>

  <div class="body">
    {#if loading}
      <p class="msg">Loading</p>
    {:else if error}
      <p class="msg err">{error}</p>
    {:else if unified.length === 0}
      <p class="msg">No differences to show.</p>
    {:else if mode === "split"}
      <table class="split">
        <tbody>
          {#each split as r}
            {#if r.kind === "hunk"}
              <tr class="hunk"><td colspan="4">{r.text}</td></tr>
            {:else if r.kind === "meta"}
              <tr class="meta"><td colspan="4">{r.text}</td></tr>
            {:else}
              <tr>
                <td class="no">{r.l?.no ?? ""}</td>
                <td class="code {r.l?.t ?? 'empty'}">{r.l?.text ?? ""}</td>
                <td class="no">{r.r?.no ?? ""}</td>
                <td class="code {r.r?.t ?? 'empty'}">{r.r?.text ?? ""}</td>
              </tr>
            {/if}
          {/each}
        </tbody>
      </table>
    {:else}
      <table class="uni">
        <tbody>
          {#each unified as r}
            {#if r.kind === "hunk"}
              <tr class="hunk"><td colspan="3">{r.text}</td></tr>
            {:else if r.kind === "meta"}
              <tr class="meta"><td colspan="3">{r.text}</td></tr>
            {:else}
              <tr>
                <td class="no">{r.oldNo ?? ""}</td>
                <td class="no">{r.newNo ?? ""}</td>
                <td class="code {r.kind}">{r.kind === "add" ? "+" : r.kind === "del" ? "-" : " "}{r.text}</td>
              </tr>
            {/if}
          {/each}
        </tbody>
      </table>
    {/if}
    {#if unified.length >= MAX_ROWS}
      <p class="msg">Large diff: only the first {MAX_ROWS} lines are shown.</p>
    {/if}
  </div>
</div>

<style>
  .dv { display: flex; flex-direction: column; height: 100%; min-height: 0; background: var(--ink); }
  .head { display: flex; align-items: center; gap: 8px; padding: 6px 12px; border-bottom: 1px solid var(--line); background: var(--panel); flex-wrap: wrap; }
  .p { font-family: var(--mono); font-size: 12px; color: var(--you); max-width: 40%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tag { font-size: 11px; color: var(--dim); border: 1px solid var(--line); border-radius: 10px; padding: 0 8px; }
  .plus { color: var(--ok); font-family: var(--mono); font-size: 12px; }
  .minus { color: var(--stop); font-family: var(--mono); font-size: 12px; }
  .sp { flex: 1; }
  .seg { display: flex; background: var(--ink); border: 1px solid var(--line); border-radius: 7px; padding: 2px; }
  .seg button { background: transparent; border: none; border-radius: 5px; padding: 1px 9px; font-size: 12px; color: var(--dim); }
  .seg button.on { background: var(--raise); color: var(--text); }
  .b { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 1px 10px; font-size: 12px; }
  .b:hover { border-color: var(--dim); }
  .body { flex: 1; min-height: 0; overflow: auto; }
  .msg { padding: 16px; color: var(--dim); }
  .msg.err { color: var(--stop); }
  table { border-collapse: collapse; width: 100%; font-family: var(--mono); font-size: 12px; }
  .split { table-layout: fixed; }
  .split td.no { width: 42px; }
  td { padding: 0 6px; vertical-align: top; }
  td.no { color: var(--dim); text-align: right; user-select: none; opacity: 0.7; }
  td.code { white-space: pre-wrap; word-break: break-word; }
  .split td.code { width: calc(50% - 42px); }
  td.add { background: rgba(95, 224, 168, 0.13); }
  td.del { background: rgba(255, 107, 122, 0.13); }
  td.empty { background: rgba(112, 132, 168, 0.06); }
  .hunk td { background: var(--raise); color: var(--dim); padding: 2px 8px; }
  .meta td { color: var(--dim); font-style: italic; padding: 2px 8px; }
</style>
