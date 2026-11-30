<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import type { Terminal as XTerm } from "@xterm/xterm";
  import type { FitAddon } from "@xterm/addon-fit";
  import { api } from "./api";

  let { workspace, shell = "cmd", active }: { workspace: string; shell?: string; active: boolean } = $props();

  let host = $state<HTMLDivElement>();
  let alive = $state(false);
  let error = $state("");
  let term: XTerm | null = null;
  let fit: FitAddon | null = null;
  let lastKey = "";
  let unlisten: (() => void)[] = [];
  let observer: ResizeObserver | null = null;

  // xterm and its stylesheet are only downloaded when the terminal is first opened
  async function build() {
    const [{ Terminal }, { FitAddon }] = await Promise.all([import("@xterm/xterm"), import("@xterm/addon-fit")]);
    await import("@xterm/xterm/css/xterm.css");

    term = new Terminal({
      fontFamily: '"Cascadia Mono", Consolas, monospace',
      fontSize: 12.5,
      scrollback: 1000, // small on purpose: saves memory
      cursorBlink: true,
      theme: {
        background: "#0f1626",
        foreground: "#d8e3f7",
        cursor: "#ffb547",
        selectionBackground: "rgba(255, 181, 71, 0.28)",
        black: "#151e33", red: "#ff6b7a", green: "#5fe0a8", yellow: "#ffb547",
        blue: "#8fb4ff", magenta: "#c4a7ff", cyan: "#6fd3e0", white: "#d8e3f7",
        brightBlack: "#7084a8", brightRed: "#ff8f9c", brightGreen: "#86efc0", brightYellow: "#ffd08a",
        brightBlue: "#b0cbff", brightMagenta: "#d9c5ff", brightCyan: "#9be5ee", brightWhite: "#ffffff",
      },
    });
    fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host!);
    fit.fit();

    term.onData((d) => api.termWrite(d));

    unlisten.push(
      await listen<string>("term-data", (e) => {
        const bin = atob(e.payload);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        term?.write(bytes);
      }),
      await listen("term-exit", () => {
        alive = false;
        term?.write("\r\n[the shell closed. Press Restart]\r\n");
      }),
    );

    observer = new ResizeObserver(() => resize());
    observer.observe(host!);
  }

  function resize() {
    if (!term || !fit || !host || host.clientWidth === 0) return; // hidden
    fit.fit();
    api.termResize(term.cols, term.rows).catch(() => {});
  }

  async function start() {
    error = "";
    try {
      if (!term) await build();
      term!.reset();
      fit!.fit();
      await api.termOpen(term!.cols, term!.rows, shell);
      alive = true;
      lastKey = `${workspace}|${shell}`;
      term!.focus();
    } catch (e) {
      error = String(e);
      alive = false;
    }
  }

  export function restart() {
    return start();
  }

  /** The last lines on screen, as plain text (for "ask the assistant about this"). */
  export function recentText(n = 60): string {
    if (!term) return "";
    const buf = term.buffer.active;
    const lines: string[] = [];
    for (let i = Math.max(0, buf.length - n); i < buf.length; i++) {
      const l = buf.getLine(i);
      if (l) lines.push(l.translateToString(true));
    }
    return lines.join("\n").trim();
  }

  // Start the first time it is shown; restart when the project folder or shell changes.
  $effect(() => {
    const key = `${workspace}|${shell}`;
    const isActive = active;
    untrack(() => {
      if (!isActive || !host) return;
      if (!term) start();
      else if (key !== lastKey) start();
      tick().then(() => {
        resize();
        term?.focus();
      });
    });
  });

  onDestroy(() => {
    unlisten.forEach((u) => u());
    observer?.disconnect();
    term?.dispose();
    api.termClose().catch(() => {});
  });
</script>

<div class="term">
  <div class="screen" bind:this={host}></div>
  {#if error}<div class="err">{error}</div>{/if}
  {#if !alive && !error && term}<div class="hint">Starting the shell</div>{/if}
</div>

<style>
  .term { position: relative; height: 100%; min-height: 0; background: var(--panel); padding: 4px 0 0 8px; }
  .screen { height: 100%; }
  .screen :global(.xterm) { height: 100%; }
  .screen :global(.xterm-viewport) { background-color: var(--panel) !important; }
  .err { position: absolute; left: 12px; bottom: 8px; color: var(--stop); font-size: 12px; }
  .hint { position: absolute; left: 12px; bottom: 8px; color: var(--dim); font-size: 12px; }
</style>
