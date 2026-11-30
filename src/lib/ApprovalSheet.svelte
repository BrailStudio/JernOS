<script lang="ts">
  import { onMount } from "svelte";
  import type { Approval } from "./api";

  let {
    req,
    onAnswer,
    onAlways,
  }: { req: Approval; onAnswer: (allow: boolean) => void; onAlways?: () => void } = $props();

  let denyBtn = $state<HTMLButtonElement>();
  const a = $derived((req.args ?? {}) as Record<string, unknown>);
  const isEdit = $derived(typeof a.old === "string" && typeof a.new === "string");
  const isWrite = $derived(req.tool === "code_write" && typeof a.content === "string");
  const pretty = $derived(JSON.stringify(req.args, null, 2));
  // tools that make sense to allow for a whole chat (an assistant working step by step)
  const canAlways = $derived(
    ["code_write", "code_edit", "look_at_screen", "mouse_click", "mouse_scroll", "browser_open", "browser_click", "browser_type"].includes(req.tool),
  );
  const clip = (s: string) => (s.length > 4000 ? s.slice(0, 4000) + "\n[more not shown]" : s);

  // Focus the safe choice first.
  onMount(() => denyBtn?.focus());
</script>

<div class="scrim">
  <div class="sheet" role="alertdialog" aria-labelledby="ap-title" aria-describedby="ap-body">
    <h2 id="ap-title">Allow {req.tool}?</h2>
    <p id="ap-body">The assistant wants to do this on your PC. Nothing happens until you choose.</p>

    {#if req.summary}
      <p class="sum">{req.summary}</p>
    {/if}

    {#if req.tool === "look_at_screen"}
      <p class="warn">A screenshot of your whole screen will be sent to your cloud AI provider. Close anything private first.</p>
    {/if}

    {#if isEdit}
      <div class="file">{String(a.path ?? "")}</div>
      <pre class="del">{clip(String(a.old))}</pre>
      <pre class="add">{clip(String(a.new))}</pre>
    {:else if isWrite}
      <div class="file">{String(a.path ?? "")}</div>
      <pre class="add">{clip(String(a.content))}</pre>
    {:else}
      <pre>{pretty}</pre>
    {/if}

    <div class="row">
      <button class="deny" bind:this={denyBtn} onclick={() => onAnswer(false)}>Deny</button>
      {#if canAlways && onAlways}
        <button onclick={onAlways}>Allow for this chat</button>
      {/if}
      <button class="allow" onclick={() => onAnswer(true)}>Allow once</button>
    </div>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgba(4, 7, 14, 0.7); display: flex; align-items: flex-end; justify-content: center; z-index: 20; }
  .sheet { width: min(620px, 100%); background: var(--panel); border: 1px solid var(--signal); border-bottom: none; border-radius: 12px 12px 0 0; padding: 18px 20px 20px; animation: rise 0.18s ease-out; }
  h2 { margin: 0 0 4px; font-size: 16px; color: var(--signal); }
  p { margin: 0 0 12px; color: var(--dim); }
  .sum { color: var(--text); font-size: 14px; margin: 0 0 10px; word-break: break-word; }
  .warn { color: var(--signal); font-size: 13px; }
  .file { font-family: var(--mono); font-size: 12px; color: var(--you); margin-bottom: 6px; }
  pre { margin: 0 0 10px; padding: 10px 12px; background: var(--ink); border: 1px solid var(--line); border-radius: 8px; font-family: var(--mono); font-size: 12px; max-height: 26vh; overflow: auto; white-space: pre-wrap; word-break: break-word; }
  pre.del { border-left: 3px solid var(--stop); }
  pre.add { border-left: 3px solid var(--ok); }
  .row { display: flex; gap: 10px; justify-content: flex-end; margin-top: 6px; flex-wrap: wrap; }
  button { padding: 7px 16px; border-radius: 8px; border: 1px solid var(--line); background: var(--raise); }
  .allow { background: var(--signal); border-color: var(--signal); color: #1a1204; font-weight: 600; }
  .deny:hover { border-color: var(--stop); color: var(--stop); }
  @keyframes rise { from { transform: translateY(24px); opacity: 0; } to { transform: none; opacity: 1; } }
</style>
