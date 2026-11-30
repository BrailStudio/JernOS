<script lang="ts">
  import { tick } from "svelte";
  import { clean, type Session } from "./session.svelte";

  let {
    session,
    title = "What should I do?",
    hint = "",
    examples = [],
    onExample,
  }: {
    session: Session;
    title?: string;
    hint?: string;
    examples?: string[];
    onExample?: (t: string) => void;
  } = $props();

  let scroller = $state<HTMLDivElement>();

  $effect(() => {
    session.messages.length;
    session.messages.at(-1)?.text;
    tick().then(() => scroller?.scrollTo({ top: scroller.scrollHeight }));
  });

  const label = (ok: boolean | undefined) => (ok === undefined ? "running" : ok ? "done" : "failed");
</script>

<div class="chat" bind:this={scroller}>
  {#if session.messages.length === 0}
    <div class="empty">
      <h1>{title}</h1>
      {#if hint}<p>{hint}</p>{/if}
      <div class="chips">
        {#each examples as ex}
          <button onclick={() => onExample?.(ex)}>{ex}</button>
        {/each}
      </div>
    </div>
  {/if}

  {#each session.messages as m}
    {#if m.role === "user"}
      <div class="msg user">{m.text}</div>
    {:else if m.role === "assistant"}
      {#if clean(m.text)}
        <div class="msg bot">{clean(m.text)}</div>
      {/if}
    {:else if m.role === "tool"}
      <details class="tool" data-state={label(m.ok)}>
        <summary><span class="tn">{m.name}</span> <span class="ts">{label(m.ok)}</span></summary>
        <pre>{m.text}</pre>
      </details>
    {:else}
      <div class="note" class:bad={m.ok === false}>{m.text}</div>
    {/if}
  {/each}

  {#if session.busy && session.cur === null}
    <div class="note">Thinking</div>
  {/if}
</div>

<style>
  .chat { overflow-y: auto; padding: 16px 14px; display: flex; flex-direction: column; gap: 10px; min-height: 0; height: 100%; }
  .msg { max-width: 88%; padding: 8px 12px; border-radius: 10px; white-space: pre-wrap; word-break: break-word; }
  .user { align-self: flex-end; background: var(--raise); border: 1px solid var(--line); color: var(--you); }
  .bot { align-self: flex-start; background: var(--panel); border: 1px solid var(--line); }
  .tool { align-self: flex-start; max-width: 92%; border-left: 2px solid var(--line); padding: 2px 0 2px 10px; }
  .tool[data-state="running"] { border-color: var(--signal); }
  .tool[data-state="done"] { border-color: var(--ok); }
  .tool[data-state="failed"] { border-color: var(--stop); }
  summary { cursor: pointer; list-style: none; }
  .tn { font-family: var(--mono); font-size: 12px; }
  .ts { color: var(--dim); font-size: 12px; margin-left: 6px; }
  .tool pre { margin: 6px 0 0; font-family: var(--mono); font-size: 12px; color: var(--dim); white-space: pre-wrap; word-break: break-word; max-height: 220px; overflow: auto; }
  .note { align-self: center; color: var(--dim); font-size: 12px; text-align: center; max-width: 90%; }
  .note.bad { color: var(--stop); }
  .empty { margin: auto; text-align: center; padding: 20px; }
  .empty h1 { margin: 0 0 6px; font-size: 22px; font-weight: 600; }
  .empty p { margin: 0 auto 16px; max-width: 440px; color: var(--dim); }
  .chips { display: flex; flex-direction: column; gap: 8px; align-items: center; }
  .chips button { background: var(--panel); border: 1px solid var(--line); border-radius: 8px; padding: 7px 14px; }
  .chips button:hover { border-color: var(--signal); }
</style>
