<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Settings } from "./api";

  let s = $state<Settings | null>(null);

  async function load() {
    try { s = await api.getSettings(); } catch { /* backend not ready */ }
  }
  onMount(load);

  const current = $derived(!s ? "auto" : s.provider === "cloud" ? `cloud:${s.preferred}` : s.provider);
  const clouds = $derived((s?.cloud ?? []).filter((c) => c.enabled));

  async function change(e: Event) {
    if (!s) return;
    const v = (e.currentTarget as HTMLSelectElement).value;
    const next = $state.snapshot(s) as Settings;
    if (v.startsWith("cloud:")) {
      next.provider = "cloud";
      next.preferred = v.slice(6);
    } else {
      next.provider = v;
    }
    await api.saveSettings(next);
    s = next;
  }
</script>

<select class="picker" value={current} onchange={change} onfocus={load} aria-label="Model">
  <option value="auto">Auto</option>
  <option value="local">Local: {s?.ollama_model ?? ""}</option>
  {#each clouds as c}
    <option value={"cloud:" + c.name}>{c.name}: {c.model}</option>
  {/each}
</select>

<style>
  .picker { background: transparent; border: none; color: var(--dim); font-size: 12px; max-width: 190px; padding: 4px 2px; text-overflow: ellipsis; }
  .picker:hover { color: var(--text); }
  .picker option { background: var(--panel); color: var(--text); }
</style>
