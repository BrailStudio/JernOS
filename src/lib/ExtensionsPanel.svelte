<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type McpServer, type PluginsInfo } from "./api";

  let {
    servers = $bindable(),
    disabled = $bindable(),
    onSave,
  }: { servers: McpServer[]; disabled: string[]; onSave: () => Promise<void> } = $props();

  let info = $state<PluginsInfo | null>(null);
  let msg = $state("");
  let argsText = $state<string[]>([]);
  let envText = $state<string[]>([]);
  let headersText = $state<string[]>([]);
  let status = $state<Record<string, string>>({});
  let busy = $state("");

  // Plain-text boxes: one argument per line, KEY=value per line.
  function rebuild() {
    argsText = servers.map((m) => m.args.join("\n"));
    envText = servers.map((m) => m.env.map((e) => `${e.key}=${e.value}`).join("\n"));
    headersText = servers.map((m) => (m.headers ?? []).map((h) => `${h.key}: ${h.value}`).join("\n"));
  }

  function sync(i: number) {
    servers[i].args = (argsText[i] ?? "").split("\n").map((x) => x.trim()).filter(Boolean);
    servers[i].env = (envText[i] ?? "")
      .split("\n")
      .map((l) => l.trim())
      .filter((l) => l.includes("="))
      .map((l) => {
        const k = l.indexOf("=");
        return { key: l.slice(0, k).trim(), value: l.slice(k + 1) };
      });
    // one header per line, written Name: value
    servers[i].headers = (headersText[i] ?? "")
      .split("\n")
      .map((l) => l.trim())
      .filter((l) => l.includes(":"))
      .map((l) => {
        const k = l.indexOf(":");
        return { key: l.slice(0, k).trim(), value: l.slice(k + 1).trim() };
      });
  }

  async function loadPlugins() {
    try {
      info = await api.pluginsInfo();
    } catch (e) {
      msg = String(e);
    }
  }

  onMount(() => {
    rebuild();
    loadPlugins();
  });

  // Tool servers are programs (usually started with npx or uvx). Check each server's own page for its current name.
  const presets = [
    { name: "filesystem", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "PUT-A-FOLDER-PATH-HERE"], env: [], url: "", headers: [] },
    { name: "fetch", command: "uvx", args: ["mcp-server-fetch"], env: [], url: "", headers: [] },
    { name: "github", command: "npx", args: ["-y", "@modelcontextprotocol/server-github"], env: [{ key: "GITHUB_PERSONAL_ACCESS_TOKEN", value: "" }], url: "", headers: [] },
    { name: "remote", command: "", args: [], env: [], url: "https://example.com/mcp", headers: [] },
    { name: "custom", command: "", args: [], env: [], url: "", headers: [] },
  ];

  function add(p: (typeof presets)[number]) {
    let name = p.name;
    let n = 2;
    while (servers.some((m) => m.name === name)) name = `${p.name}${n++}`;
    servers.push({
      name,
      command: p.command,
      args: [...p.args],
      env: p.env.map((e) => ({ ...e })),
      url: p.url,
      headers: p.headers.map((h) => ({ ...h })),
      enabled: true,
    });
    rebuild();
  }

  function remove(i: number) {
    const [gone] = servers.splice(i, 1);
    api.mcpStop(gone.name).catch(() => {});
    rebuild();
  }

  async function connect(i: number) {
    sync(i);
    const name = servers[i].name;
    busy = name;
    status[name] = "Connecting (the first start can take a minute while it downloads)";
    try {
      await onSave(); // the backend needs the saved settings
      const tools = await api.mcpRefresh(name);
      status[name] = `Ready: ${tools.length} tool${tools.length === 1 ? "" : "s"} (${tools.slice(0, 4).map((t) => t.name).join(", ")}${tools.length > 4 ? ", ..." : ""})`;
    } catch (e) {
      status[name] = String(e);
    }
    busy = "";
  }

  function togglePlugin(name: string, on: boolean) {
    if (on) disabled = disabled.filter((d) => d !== name);
    else if (!disabled.includes(name)) disabled = [...disabled, name];
  }

  async function installPlugin() {
    const dir = await open({ directory: true, multiple: false, title: "Choose a plugin folder (it contains plugin.json)" });
    if (typeof dir !== "string") return;
    try {
      msg = `Installed plugin ${await api.pluginsInstall(dir)}`;
      await loadPlugins();
    } catch (e) {
      msg = String(e);
    }
  }

  async function run(label: string, f: () => Promise<unknown>) {
    msg = "";
    try {
      await f();
      await loadPlugins();
    } catch (e) {
      msg = `${label}: ${e}`;
    }
  }
</script>

<div class="ext">
  <h4>Plugins</h4>
  <p class="hint">A plugin is a folder with a <code>plugin.json</code> that describes tools, each one a command to run. Nothing runs through a shell, and every call asks first and shows the exact command. Install only plugins you trust.</p>
  <div class="btns">
    <button class="x" onclick={() => run("Open", api.pluginsOpenFolder)}>Open plugins folder</button>
    <button class="x" onclick={() => run("Reload", async () => { info = await api.pluginsReload(); })}>Reload</button>
    <button class="x" onclick={installPlugin}>Install from folder</button>
    <button class="x" onclick={() => run("Example", async () => { await api.pluginsExample(); info = await api.pluginsReload(); })}>Create example</button>
  </div>
  {#if info}
    <p class="hint">Folder: {info.dir}</p>
    {#each info.plugins as p (p.name)}
      <div class="card">
        <label class="inline">
          <input type="checkbox" checked={!disabled.includes(p.name)} onchange={(e) => togglePlugin(p.name, (e.currentTarget as HTMLInputElement).checked)} />
          <strong>{p.name}</strong> <span class="dim">{p.version}</span>
        </label>
        <div class="dim">{p.description}</div>
        {#each p.tools as t}<div class="tl"><code>{t.name}</code> {t.description}</div>{/each}
      </div>
    {/each}
    {#each info.errors as er}<p class="err">{er}</p>{/each}
    {#if info.plugins.length === 0 && info.errors.length === 0}<p class="hint">No plugins yet. Press Create example to see how one looks.</p>{/if}
  {/if}
  {#if msg}<p class="hint">{msg}</p>{/if}

  <h4>Tool servers (MCP)</h4>
  <p class="hint">MCP is a standard way for programs to offer tools, such as GitHub, web fetching or file access. A server is either a program on this PC (runs only when needed, stops after two idle minutes, runs with your permissions; needs Node.js for npx or uv for uvx) or a service on the network (enter its address and, if needed, a token header). Add only servers you trust: their tools can read and change things. Tokens and header values are stored in the system secret store. The browser sign-in (OAuth) flow is not supported; use a token.</p>
  <div class="btns">
    {#each presets as p}<button class="x" onclick={() => add(p)}>+ {p.name}</button>{/each}
  </div>

  {#each servers as m, i (i)}
    <div class="card">
      <div class="head">
        <strong>{m.name}</strong>
        <label class="inline"><input type="checkbox" bind:checked={m.enabled} /> On</label>
        <button class="x" onclick={() => remove(i)}>Remove</button>
      </div>
      <label>Name <input bind:value={m.name} /></label>
      <label>Address, for a server on the network
        <input bind:value={m.url} placeholder="https://example.com/mcp (leave Program empty)" />
      </label>
      <label>Headers (one per line, Name: value), for example a token
        <textarea rows="2" bind:value={headersText[i]} oninput={() => sync(i)} placeholder="Authorization: Bearer ..."></textarea>
      </label>
      <label>Program, for a server on this PC <input bind:value={m.command} placeholder="npx, uvx, node, python, or a full path" /></label>
      <label>Arguments (one per line)
        <textarea rows="3" bind:value={argsText[i]} oninput={() => sync(i)}></textarea>
      </label>
      <label>Environment (KEY=value per line, for tokens)
        <textarea rows="2" bind:value={envText[i]} oninput={() => sync(i)}></textarea>
      </label>
      <button class="x" onclick={() => connect(i)} disabled={busy === m.name || (!m.command.trim() && !m.url.trim())}>
        {busy === m.name ? "Connecting" : "Connect and list tools"}
      </button>
      {#if status[m.name]}<p class="hint">{status[m.name]}</p>{/if}
    </div>
  {/each}
  <p class="hint">After connecting, the server's tools appear in Tool permissions. Every call asks first unless you set that tool to Always allow. Press Save settings to keep your changes.</p>
</div>

<style>
  .ext h4 { margin: 14px 0 6px; font-size: 13px; }
  .hint { color: var(--dim); font-size: 12px; margin: 4px 0 8px; }
  .err { color: var(--stop); font-size: 12px; margin: 2px 0; }
  .btns { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 8px; }
  .x { background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 3px 10px; font-size: 12px; }
  .x:hover:not(:disabled) { border-color: var(--dim); }
  .card { background: var(--ink); border: 1px solid var(--line); border-radius: 8px; padding: 9px 10px; margin-bottom: 8px; }
  .head { display: flex; align-items: center; gap: 8px; margin-bottom: 6px; }
  .head strong { margin-right: auto; }
  label { display: block; margin-bottom: 8px; color: var(--dim); font-size: 12px; }
  label.inline { display: inline-flex; align-items: center; gap: 6px; color: var(--text); margin-bottom: 4px; }
  label.inline input { width: auto; margin: 0; }
  input:not([type="checkbox"]), textarea { display: block; width: 100%; margin-top: 4px; padding: 5px 8px; background: var(--panel); border: 1px solid var(--line); border-radius: 6px; color: var(--text); font-family: var(--mono); font-size: 12px; }
  textarea { resize: vertical; }
  .dim { color: var(--dim); font-size: 12px; }
  .tl { font-size: 12px; color: var(--dim); }
  code { font-family: var(--mono); font-size: 11px; background: var(--panel); padding: 0 4px; border-radius: 4px; color: var(--text); }
</style>
