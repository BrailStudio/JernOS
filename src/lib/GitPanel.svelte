<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api } from "./api";

  let {
    workspace,
    refreshKey = 0,
    active,
    onDiff,
    onOpenFile,
    onCount,
  }: {
    workspace: string;
    refreshKey?: number;
    active: boolean;
    onDiff: (d: { path: string; staged: boolean; untracked: boolean }) => void;
    onOpenFile: (path: string) => void;
    onCount?: (n: number) => void;
  } = $props();

  type GFile = { path: string; index: string; worktree: string };
  type Commit = { hash: string; author: string; when: string; subject: string };

  let st = $state<{ is_repo: boolean; branch?: string; ahead?: number; behind?: number; merging?: boolean; files?: GFile[] } | null>(null);
  let mergeFrom = $state("");
  let error = $state("");
  let info = $state("");
  let busy = $state(false);
  let message = $state("");
  let branches = $state<string[]>([]);
  let newBranch = $state("");
  let commits = $state<Commit[]>([]);
  let armed = $state("");
  let selected = $state("");
  let root = $state<HTMLDivElement>();

  // both sides changed: git writes <<<<<<< markers into the file
  const isConflict = (f: GFile) => ["DD", "AU", "UD", "UA", "DU", "AA", "UU"].includes(f.index + f.worktree);

  const files = $derived(st?.files ?? []);
  const conflicts = $derived(files.filter(isConflict));
  const untracked = $derived(files.filter((f) => f.index === "?"));
  const staged = $derived(files.filter((f) => !isConflict(f) && f.index !== " " && f.index !== "?"));
  const changed = $derived(files.filter((f) => !isConflict(f) && f.index !== "?" && f.worktree !== " "));

  async function refresh(quiet = false) {
    if (!workspace) return;
    try {
      st = await api.git("status");
      onCount?.(st?.files?.length ?? 0);
      if (!quiet) error = "";
    } catch (e) {
      if (!quiet) error = String(e);
    }
  }

  $effect(() => {
    workspace;
    refreshKey;
    active;
    untrack(() => {
      if (active) refresh();
    });
  });

  onMount(() => {
    // light polling, only while this tab is visible and the window is in front
    const t = setInterval(() => {
      // only when the Changes tab is actually on screen (a hidden element has no offsetParent)
      if (root && root.offsetParent !== null && !busy && !document.hidden && document.hasFocus()) refresh(true);
    }, 8000);
    return () => clearInterval(t);
  });

  async function run(op: string, args: Record<string, unknown> = {}, ok = "") {
    busy = true;
    error = "";
    info = "";
    try {
      const r = await api.git(op, args);
      info = ok || (typeof r?.output === "string" ? r.output : "");
      await refresh();
      return r;
    } catch (e) {
      error = String(e);
      return null;
    } finally {
      busy = false;
    }
  }

  const stage = (p: string) => run("stage", { paths: [p] });
  const unstage = (p: string) => run("unstage", { paths: [p] });

  async function discard(f: GFile) {
    if (armed !== f.path) {
      armed = f.path;
      return;
    }
    armed = "";
    await run("discard", { path: f.path, untracked: f.index === "?" });
  }

  function open(f: GFile, isStaged: boolean) {
    selected = f.path + (isStaged ? "#s" : "#w");
    onDiff({ path: f.path, staged: isStaged, untracked: f.index === "?" });
  }

  async function commit() {
    const r = await run("commit", { message }, "Committed");
    if (r) {
      message = "";
      commits = [];
    }
  }

  async function suggest() {
    busy = true;
    error = "";
    try {
      const r = await api.git("diff", { staged: true });
      let d = String(r.diff ?? "");
      if (!d.trim()) {
        error = "Stage some changes first.";
        return;
      }
      if (d.length > 6000) d = d.slice(0, 6000) + "\n[diff cut]";
      const text = await api.askOnce(
        "You write git commit messages. Reply with only the message: a summary line of at most 72 characters in the imperative mood, then optionally a blank line and a few short bullet points. No quotes and no markdown fences.",
        `Write a commit message for this staged diff:\n\n${d}`,
      );
      message = text.trim().replace(/^["'`]+|["'`]+$/g, "");
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function loadBranches() {
    try {
      branches = (await api.git("branches")).branches ?? [];
    } catch {
      /* no commits yet */
    }
  }

  async function checkout(name: string) {
    if (!name || name === st?.branch) return;
    await run("checkout", { name });
    await loadBranches();
  }

  async function createBranch() {
    const name = newBranch.trim();
    if (!name) return;
    const r = await run("checkout", { name, create: true }, `Switched to new branch ${name}`);
    if (r) {
      newBranch = "";
      await loadBranches();
    }
  }

  async function merge() {
    if (!mergeFrom) return;
    const r = await run("merge", { name: mergeFrom }, "");
    if (r?.conflicts) info = "The merge has conflicts. Open the files under Merge conflicts, resolve them, then press Mark resolved (+).";
    else if (r) info = r.output || "Merged";
    mergeFrom = "";
  }

  async function loadLog() {
    try {
      commits = (await api.git("log")).commits ?? [];
    } catch {
      commits = [];
    }
  }

  const badge = (c: string) => (c === "?" ? "U" : c);
</script>

<div class="git" bind:this={root}>
  {#if !workspace}
    <p class="hint pad">Choose a project folder first.</p>
  {:else if st && !st.is_repo}
    <div class="pad">
      <p>This folder is not a git repository yet.</p>
      <button class="btn" onclick={() => run("init", {}, "Repository created")} disabled={busy}>Create a repository here</button>
      {#if error}<p class="err">{error}</p>{/if}
    </div>
  {:else if st}
    <div class="top">
      <select
        class="branch"
        value={st.branch}
        onfocus={loadBranches}
        onchange={(e) => checkout((e.currentTarget as HTMLSelectElement).value)}
        aria-label="Branch"
        title="Switch branch"
      >
        <option value={st.branch}>{st.branch || "(no branch)"}</option>
        {#each branches.filter((b) => b !== st?.branch) as b}<option value={b}>{b}</option>{/each}
      </select>
      <button class="ic" onclick={() => run("pull", {}, "")} disabled={busy} title="Pull (fast-forward only)">Pull{st.behind ? ` ${st.behind}` : ""}</button>
      <button class="ic" onclick={() => run("push", {}, "Pushed")} disabled={busy} title="Push">Push{st.ahead ? ` ${st.ahead}` : ""}</button>
      <button class="ic" onclick={() => refresh()} disabled={busy} title="Refresh">Refresh</button>
    </div>

    {#if st.merging}
      <div class="merge">
        <span>Merge in progress</span>
        <button class="mini" onclick={() => run("merge_abort", {}, "Merge cancelled")} disabled={busy}>Abort</button>
        <button class="mini fin" onclick={() => run("merge_continue", {}, "Merge committed")} disabled={busy || conflicts.length > 0} title={conflicts.length ? "Resolve all conflicts first" : "Create the merge commit"}>Finish merge</button>
      </div>
    {/if}

    <div class="scroll">
      {#if conflicts.length}
        <div class="sec bad"><span>Merge conflicts ({conflicts.length})</span></div>
        {#each conflicts as f (f.path)}
          <div class="row">
            <button class="name" onclick={() => onOpenFile(f.path)} title="Open {f.path} and choose a side">
              <span class="b C">!</span>{f.path}
            </button>
            <button class="act" onclick={() => run("stage", { paths: [f.path], resolve: true }, "Marked resolved")} disabled={busy} aria-label="Mark {f.path} resolved" title="Mark resolved (stage)">+</button>
          </div>
        {/each}
      {/if}

      <div class="sec">
        <span>Staged ({staged.length})</span>
        {#if staged.length}<button class="mini" onclick={() => run("unstage_all")} disabled={busy}>Unstage all</button>{/if}
      </div>
      {#each staged as f (f.path)}
        <div class="row" class:sel={selected === f.path + "#s"}>
          <button class="name" onclick={() => open(f, true)} title={f.path}>
            <span class="b {badge(f.index)}">{badge(f.index)}</span>{f.path}
          </button>
          <button class="act" onclick={() => unstage(f.path)} disabled={busy} aria-label="Unstage {f.path}" title="Unstage">−</button>
        </div>
      {/each}

      <div class="sec">
        <span>Changes ({changed.length + untracked.length})</span>
        {#if changed.length + untracked.length}<button class="mini" onclick={() => run("stage_all")} disabled={busy}>Stage all</button>{/if}
      </div>
      {#each [...changed, ...untracked] as f (f.path + f.index)}
        <div class="row" class:sel={selected === f.path + "#w"}>
          <button class="name" onclick={() => open(f, false)} title={f.path}>
            <span class="b {f.index === '?' ? 'U' : badge(f.worktree)}">{f.index === "?" ? "U" : badge(f.worktree)}</span>{f.path}
          </button>
          <button class="act del" class:armed={armed === f.path} onclick={() => discard(f)} disabled={busy} aria-label="Discard changes in {f.path}" title={armed === f.path ? "Click again to discard" : "Discard changes"}>{armed === f.path ? "Sure?" : "×"}</button>
          <button class="act" onclick={() => stage(f.path)} disabled={busy} aria-label="Stage {f.path}" title="Stage">+</button>
        </div>
      {/each}
      {#if files.length === 0}<p class="hint pad">No changes. Everything is committed.</p>{/if}

      <details class="hist" ontoggle={(e) => { if ((e.currentTarget as HTMLDetailsElement).open) loadLog(); }}>
        <summary>Recent commits</summary>
        {#each commits as c}
          <div class="commit"><span class="h">{c.hash}</span> {c.subject}<div class="m">{c.author}, {c.when}</div></div>
        {/each}
      </details>

      <details class="hist" ontoggle={(e) => { if ((e.currentTarget as HTMLDetailsElement).open) loadBranches(); }}>
        <summary>Branches</summary>
        <div class="nb">
          <input bind:value={newBranch} placeholder="new-branch-name" aria-label="New branch name" onkeydown={(e) => { if (e.key === "Enter") createBranch(); }} />
          <button class="mini" onclick={createBranch} disabled={busy || !newBranch.trim()}>Create</button>
        </div>
        <div class="nb">
          <select bind:value={mergeFrom} aria-label="Branch to merge into the current one">
            <option value="">Merge a branch into {st.branch}</option>
            {#each branches.filter((b) => b !== st?.branch) as b}<option value={b}>{b}</option>{/each}
          </select>
          <button class="mini" onclick={merge} disabled={busy || !mergeFrom}>Merge</button>
        </div>
      </details>
    </div>

    <div class="commitbox">
      {#if error}<p class="err">{error}</p>{/if}
      {#if info}<p class="ok">{info}</p>{/if}
      <textarea rows="3" placeholder="Commit message" bind:value={message} aria-label="Commit message"></textarea>
      <div class="crow">
        <button class="mini" onclick={suggest} disabled={busy || staged.length === 0} title="Sends your staged changes to your AI model">Suggest message</button>
        <button class="commit-btn" onclick={commit} disabled={busy || staged.length === 0 || !message.trim()}>Commit</button>
      </div>
    </div>
  {:else}
    <p class="hint pad">Reading changes</p>
  {/if}
</div>

<style>
  .git { display: flex; flex-direction: column; height: 100%; min-height: 0; background: var(--panel); border-right: 1px solid var(--line); }
  .pad { padding: 10px; }
  .hint { color: var(--dim); font-size: 12px; }
  .top { display: flex; gap: 4px; padding: 6px; border-bottom: 1px solid var(--line); flex-wrap: wrap; }
  .branch { flex: 1; min-width: 80px; background: var(--ink); border: 1px solid var(--line); border-radius: 5px; padding: 2px 4px; font-size: 12px; }
  .ic, .mini { background: transparent; border: 1px solid var(--line); border-radius: 5px; padding: 1px 7px; font-size: 11px; color: var(--dim); }
  .ic:hover, .mini:hover:not(:disabled) { color: var(--text); border-color: var(--dim); }
  .scroll { flex: 1; min-height: 0; overflow: auto; }
  .sec { display: flex; align-items: center; justify-content: space-between; padding: 8px 8px 3px; font-size: 11px; color: var(--dim); font-weight: 600; }
  .row { display: flex; align-items: center; }
  .row:hover, .row.sel { background: var(--raise); }
  .row.sel { box-shadow: inset 2px 0 0 var(--signal); }
  .name { flex: 1; min-width: 0; display: flex; align-items: center; gap: 6px; text-align: left; background: transparent; border: none; padding: 2px 8px; font-size: 12.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .b { width: 14px; text-align: center; font-family: var(--mono); font-size: 11px; font-weight: 700; flex-shrink: 0; }
  .sec.bad { color: var(--stop); }
  .merge { display: flex; align-items: center; gap: 6px; padding: 5px 8px; background: rgba(255, 181, 71, 0.12); border-bottom: 1px solid var(--line); font-size: 12px; }
  .merge span { flex: 1; color: var(--signal); }
  .mini.fin:not(:disabled) { color: #1a1204; background: var(--signal); border-color: var(--signal); }
  .nb select { flex: 1; min-width: 0; background: var(--ink); border: 1px solid var(--line); border-radius: 5px; padding: 2px 4px; font-size: 12px; }
  .b.C { color: var(--stop); }
  .b.M { color: var(--signal); } .b.A, .b.U { color: var(--ok); } .b.D { color: var(--stop); } .b.R { color: var(--you); }
  .act { background: transparent; border: none; color: var(--dim); width: 22px; font-size: 14px; flex-shrink: 0; }
  .act:hover:not(:disabled) { color: var(--text); }
  .act.del:hover { color: var(--stop); }
  .act.del.armed { color: var(--stop); width: auto; padding: 0 6px; font-size: 11px; }
  .hist { padding: 4px 8px; font-size: 12px; border-top: 1px solid var(--line); margin-top: 8px; }
  .hist summary { cursor: pointer; color: var(--dim); }
  .commit { padding: 3px 0; }
  .commit .h { font-family: var(--mono); color: var(--signal); }
  .commit .m { color: var(--dim); font-size: 11px; }
  .nb { display: flex; gap: 4px; margin-top: 4px; }
  .nb input { flex: 1; min-width: 0; background: var(--ink); border: 1px solid var(--line); border-radius: 5px; padding: 2px 6px; font-size: 12px; }
  .commitbox { border-top: 1px solid var(--line); padding: 6px; }
  textarea { width: 100%; resize: none; background: var(--ink); border: 1px solid var(--line); border-radius: 6px; padding: 5px 7px; font-size: 12px; }
  .crow { display: flex; justify-content: space-between; align-items: center; margin-top: 5px; }
  .commit-btn { background: var(--signal); border: none; border-radius: 6px; padding: 3px 14px; color: #1a1204; font-weight: 600; font-size: 12px; }
  .commit-btn:disabled { opacity: 0.4; }
  .err { color: var(--stop); font-size: 12px; margin: 0 0 4px; word-break: break-word; }
  .ok { color: var(--ok); font-size: 12px; margin: 0 0 4px; word-break: break-word; }
  .btn { background: var(--signal); border: none; border-radius: 6px; padding: 5px 12px; color: #1a1204; font-weight: 600; }
</style>
