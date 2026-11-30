<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Mem } from "./api";

  let mem = $state<Mem | null>(null);
  let freeing = $state(false);

  async function refresh() {
    try { mem = await api.mem(); } catch { /* backend not ready yet */ }
  }

  onMount(() => {
    refresh();
    // Poll slowly and only while the window is visible: the monitor must not cost RAM or CPU itself.
    const t = setInterval(() => { if (!document.hidden) refresh(); }, 4000);
    return () => clearInterval(t);
  });

  async function free() {
    freeing = true;
    try { await api.unload(); } catch { /* Ollama may not be running */ }
    await new Promise((r) => setTimeout(r, 700));
    await refresh();
    freeing = false;
  }

  const gb = (mb: number) => (mb / 1024).toFixed(1);
  let tone = $derived(!mem ? "ok" : mem.free_mb < 600 ? "stop" : mem.free_mb < 1200 ? "warn" : "ok");
</script>

<div class="membar" data-tone={tone}>
  <div class="track" role="meter" aria-label="Memory in use" aria-valuemin="0" aria-valuemax="100" aria-valuenow={mem?.used_pct ?? 0}>
    <div class="fill" style:width="{mem?.used_pct ?? 0}%"></div>
  </div>
  <span class="label">
    {#if mem}{gb(mem.free_mb)} GB free of {gb(mem.total_mb)} GB{:else}Reading memory{/if}
  </span>
  <button class="free" onclick={free} disabled={freeing}>{freeing ? "Freeing" : "Free RAM"}</button>
</div>

<style>
  .membar { display: flex; align-items: center; gap: 12px; min-width: 0; flex: 1; }
  .track { flex: 1; min-width: 60px; max-width: 280px; height: 6px; background: var(--line); border-radius: 3px; overflow: hidden; }
  .fill { height: 100%; background: var(--ok); transition: width 0.6s ease, background 0.3s; }
  [data-tone="warn"] .fill { background: var(--signal); }
  [data-tone="stop"] .fill { background: var(--stop); }
  .label { color: var(--dim); font-family: var(--mono); font-size: 12px; white-space: nowrap; }
  .free { background: transparent; border: 1px solid var(--line); color: var(--text); padding: 3px 10px; border-radius: 6px; font-size: 12px; }
  .free:hover:not(:disabled) { border-color: var(--signal); color: var(--signal); }
</style>
