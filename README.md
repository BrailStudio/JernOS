# Jern OS

A lightweight desktop assistant that can act on your PC (browse files, open apps, run commands, keep notes), built to run on a **4 GB RAM** machine.

Stack: Tauri 2 (Rust) + Svelte 5 + SQLite. No Electron.

## Run it

1. Install: [Rust](https://rustup.rs), [Node 20+](https://nodejs.org), and on Windows the WebView2 runtime (already in Windows 11).
2. Local model (optional but recommended): install [Ollama](https://ollama.com), then `ollama pull qwen2.5:1.5b`
3. In this folder:

```
npm install
npm run icons      # one time: generates src-tauri/icons from app-icon.png
npm run tauri dev
```

Release build: `npm run tauri build`

Cloud model (optional): open Settings in the app and paste an Anthropic API key. With the default "Automatic" mode, short prompts run locally and long prompts or low-memory moments go to the cloud.

## How it stays small (4 GB target)

- **Resource governor** (`crates/agent-core/src/governor.rs`): only one heavy job at a time, and a free-RAM check before loading a local model.
- **Model unloads itself**: Ollama is told `keep_alive: 60s`, so RAM comes back when you stop chatting. The **Free RAM** button unloads it immediately.
- **Small context**: 3072 tokens by default, only the last 12 messages are sent.
- **Auto routing**: local when there is room, cloud when there isn't, with automatic fallback between providers.
- **No GPU effects**: flat UI, no blur or glass, memory meter polls every 4 s and only while visible.
- **Tray**: closing the window hides it; the app keeps running at low idle cost.

## Chat and Cowork

The header has two spaces, like the Claude app:

- **Chat**: the everyday assistant (PC control, voice, notes).
- **Cowork**: a code editor with an assistant beside it. Choose a project folder, then: file explorer on the left, tabs and editor in the middle, coding assistant on the right, and a **Terminal** panel at the bottom.

Each space has its own conversation. The model picker under each message box switches between Auto, Local and any cloud provider you added.

### Terminal

The Terminal button opens a real interactive terminal in your project folder (a pseudo-terminal, so colors, arrow-key history, `npm`/`git` prompts and programs like `python` or `node` all work; needs Windows 10 version 1809 or newer). It starts the first time you open it, so it costs no memory until then.

- It uses **cmd** by default because PowerShell needs much more memory on a 4 GB PC. You can switch to PowerShell in the panel.
- **Ask the assistant about this** sends the last 60 lines on screen to the coding assistant ("explain and fix this error"). Check that nothing private is on screen first.
- **Taller** makes the panel bigger, **Restart** starts a fresh shell, and it restarts by itself when you change project folder.
- The **Run a command** tab runs one command and shows its output, handy for quick checks.
- The assistant itself does not type into your terminal; it runs its own commands (which ask for approval) and shows their output in the chat.

### AI suggestions while you type

Press **AI suggestions** in the Cowork toolbar. When you pause at the end of a line, grey "ghost" text appears after your cursor. **Tab** accepts it, **Esc** (or just keep typing) dismisses it.

- It is **off by default** because each suggestion is a request to your AI model and sends the code around your cursor (about 1500 characters before it and 500 after) to that provider. Turn it on only for projects you are happy to send.
- It waits until you pause for about a second, asks at most once every 2 seconds, never asks while the assistant is working, and drops an answer if you kept typing. Suggestions are short (a line, at most three).
- It uses the same model choice as Cowork (the cloud provider marked "Use first" if you have one). A small, fast model is best for this; a large one is slower and costs more per keystroke pause.

### Merge conflicts

When a merge (or pull) leaves conflicts, the Changes tab shows a red **Merge conflicts** section. Click a file to open it: each conflict block is colored (green is your side, blue is the incoming side) with a bar above it:

**Accept current** | **Accept incoming** | **Accept both** | **Ask the assistant**

The assistant button asks the coding assistant to read the file, work out what both sides intended, and fix it (it asks before editing, like always). When a file is done, save it and press **+** (Mark resolved) next to it; it refuses if conflict markers are still in the file. When every conflict is resolved, a **Merge in progress** bar at the top of the panel lets you press **Finish merge**, or **Abort** to undo the merge. You can also start a merge from **Branches** at the bottom of the panel.

### Git: Changes tab and diffs

The left side of Cowork has two tabs: **Files** and **Changes**. Changes is a small source control panel that uses the `git` already installed on your PC (install Git for Windows from git-scm.com if you do not have it), so it adds almost no memory.

- Branch picker, **Pull** (fast-forward only), **Push** (it sets the upstream for you the first time), and a number next to the tab showing how many files changed.
- Lists **Staged**, **Changes** and new (**U**) files. **+** stages a file, **−** unstages it, **×** discards your changes (click twice; new files go to the Recycle Bin, never permanently deleted). **Stage all** and **Unstage all** are there too.
- Click a file to see its diff in the middle pane, **side by side** (removed lines on the left, added on the right) or **unified**. **Open file** jumps to it in the editor.
- **Commit** with a message, or press **Suggest message**: it sends only your staged diff (cut to 6000 characters) to your AI model, preferring a cloud provider, and fills in a commit message you can edit. Skip it if you do not want code sent to a cloud service.
- **Recent commits** and **New branch** are in folding sections at the bottom. A folder with no repository offers **Create a repository here**.
- It refreshes when you save a file, when the assistant changes files, and every 8 seconds while the tab is open and the window is in front.
- It never asks for a password on a hidden terminal: if a push needs a login, set up Git Credential Manager (it comes with Git for Windows) or push from the terminal tab once.

### Coding with the assistant

The assistant in Cowork can look through the project, read files, search, edit, create files and run commands, always inside your project folder (it cannot touch anything outside it). Every edit and command asks first, and edits show a red and green diff. Press **Allow edits this chat** to stop being asked for file edits until you press New chat. Files it changes are reloaded in the editor automatically. "Include open file" tells it which file and which selected text you mean.

Tips: small local models are weak at coding. For real work add a cloud provider (Settings) and pick it in the model picker. The assistant uses `git` through the Output panel's command tool, so "commit these changes" works if git is installed.

### Why not a full VS Code fork

VS Code itself (and forks of it) idle at roughly 0.5 to 1.5 GB of RAM, which does not fit next to a local model on a 4 GB PC. The Cowork editor uses CodeMirror 6, the same style of editor with syntax colors, search, folding, bracket matching and the usual shortcuts (Ctrl+S, Ctrl+F, Ctrl+Z), at a small fraction of the memory. If you want the real thing, the **Open in VS Code** button opens the same folder in it.

### Low-memory design

- The editor is created only the first time you open Cowork, and only one editor view exists at a time (tabs just keep a small saved state; at most 8 tabs are kept).
- Language support (JavaScript, TypeScript, Python, Rust, HTML, CSS, JSON, Markdown) loads only when you open that kind of file.
- The explorer loads one folder at a time and hides `node_modules`, `.git`, `target` and similar. Files over 1 MB are not opened.
- The terminal library (xterm.js) is downloaded only when you first open the terminal, keeps just 1000 lines of history, and uses the light text renderer.
- Only one AI request runs at a time, and the local model unloads itself when idle.

## Installing and uninstalling

**Windows installer** (built by the GitHub workflow, per-user, no admin needed): it installs the app, adds an uninstaller to Windows Settings > Apps, and the installer lets you choose options such as the install folder and a desktop shortcut on its last page. This part is Tauri's standard installer; I could not test it here, so check those pages on your first build.

**First-run setup wizard** (opens the first time the app starts, and any time from Settings > Project folder and setup):

1. **Folder**: choose where downloads go (it suggests `D:\JernOS` if you have a D: drive). Nothing large is stored on C:.
2. **Downloads**: tick what you want. Local AI downloads Ollama into that folder (silent install, models stored there too) and pulls your chosen model. Offline speech downloads the whisper.cpp program and a small model.
3. **Shortcuts**: desktop shortcut, Start menu shortcut, start with Windows (yes or no for each).
4. **Install**: shows progress. If one download fails, the others still finish and the problem is listed.

**Uninstall tab** (same wizard): remove shortcuts, remove start with Windows, uninstall Ollama (only if Jern OS installed it), and delete the downloads folder (you must type DELETE, and only folders Jern OS itself created can be deleted). The **Open the app uninstaller** button starts the Windows uninstaller, which has a checkbox to also delete the app's saved settings.

Download addresses (Ollama, whisper.cpp, model files) are constants at the top of `crates/agent-core/src/setup.rs`. If a download ever fails with a 404, update the address there.

## Screen vision and mouse

Say something like "open the Settings app and turn on dark mode" and the assistant can look at your screen and click, one step at a time:

1. `look_at_screen` takes a screenshot and sends it to your **cloud** provider along with your next message (small local models cannot read images, so this needs a provider with an API key; use one that supports images, such as Claude, GPT-4o or Gemini).
2. The assistant picks a spot in the picture and calls `mouse_click` (left or right, single or double) or `mouse_scroll`. Positions are converted from screenshot pixels to real screen pixels, including on scaled (high DPI) and multi-monitor setups.
3. It looks again to check the result, and repeats until done (up to 6 steps per request in Chat).

Only the newest screenshot is kept in the conversation, to save memory and money. Each screenshot and click asks for approval; **Allow for this chat** lets it work through a task without asking every step.

**Stop it any time:** the red **Stop** button replaces Send while it works, and **Ctrl+Alt+X** stops it from anywhere (even while another window is in front). Stopping also answers any open question with "deny".

Be careful: do not leave it clicking unattended, close private windows before it looks at the screen, and keep banking or password windows out of view. Clicking is a blunt tool, so for normal tasks the assistant prefers `open_app`, `send_keys` and the file tools.

Global hotkeys: **Ctrl+Alt+Space** talk, **Ctrl+Alt+X** stop.

## Browser control

Ask things like "go to the weather site and tell me tomorrow's forecast" or "search for flights and open the first result". The assistant drives **your own Microsoft Edge** (or Chrome if there is no Edge) in a **separate, visible window with its own profile**, so you can watch every step, log in to a site yourself, or take over at any moment. Nothing extra is installed.

How it works: `browser_open` opens an address and reads the page as plain text plus a **numbered list of buttons, links and fields**. The assistant then calls `browser_click` or `browser_type` with those numbers, and gets the updated page back. This is far cheaper and more reliable than looking at screenshots and clicking pixels. Also: `browser_read`, `browser_scroll`, `browser_back`, `browser_close`.

Safety:
- Opening an address, clicking and typing each ask first, and the approval sheet says in words what will happen (for example *Click [5] button "Sign in" on example.com*). **Allow for this chat** lets it work through a task.
- It **never types into password fields**; it tells you to type the password yourself in the browser window.
- Only `http` and `https` addresses can be opened.
- Page text is passed to the model labelled as untrusted data, and the assistant is told never to follow instructions found in a web page. This reduces, but cannot completely remove, the risk of a malicious page trying to steer an AI (called prompt injection). Do not point it at sites you do not trust while it has other powers, and keep an eye on the approval prompts. The Stop button and **Ctrl+Alt+X** work here too.
- The browser keeps its own login cookies in its profile folder (inside your downloads folder, or `%LOCALAPPDATA%\JernOS`). Anything you log in to there, the assistant could act on. Log out or delete that folder if you want a clean slate. Your normal browser profile is never touched.

Memory: a browser window needs several hundred MB. On a small PC Jern OS frees the local model first, and refuses to start the browser if free memory is under about 600 MB. Close the window (or ask the assistant to) when you are done; it also closes when Jern OS exits. If neither Edge nor Chrome is found, set the program path in Settings > Project folder and setup.

## Memory

Say "remember that my router password is in the kitchen drawer" and the assistant saves a note (a local SQLite file on your PC). Later, "where did I put the router password?" finds it. Open **Settings > Memory (notes)** to see, search, add and delete every note.

**Search by words** always works and costs nothing.

**Search by meaning** (optional, off by default) also finds notes that share no words with your question ("wifi code" finds the router note). Each note is turned into a short list of numbers (an embedding) by a tiny model, stored in the same file, and compared with plain arithmetic. There is no extra program or big library: a few thousand notes take a few MB and a search takes milliseconds. Words and meaning are combined, best of both.

- **Local** (private, free): uses a small Ollama model, `all-minilm`, about 45 MB. Run `ollama pull all-minilm` once, or tick *Smarter memory search* in the setup wizard. It is tiny, so Ollama can keep it next to your chat model. If you run out of memory, set the embedding model to the same model as your chat model instead (lower quality, but nothing extra to load).
- **Cloud**: any OpenAI-compatible provider that offers embeddings (OpenAI and Gemini do; some others do not). Your notes are sent to that provider to be indexed. Choose Local if that matters.
- After switching it on (or changing the model) press **Index my notes now**. New notes are indexed as they are saved.
- **Use matching notes automatically in Chat** adds the closest notes to what you just said (up to three, only above a strictness you choose), so the assistant already knows things you told it before without being asked. It adds a small delay for the lookup, and with a cloud chat model those notes are sent along with your message. It is off until you turn it on.

## API keys and secrets

API keys for cloud providers, and tokens you give tool servers, are stored in the **Windows Credential Manager** (the operating system's secret store), not in `settings.json`. The settings file only lists the *names* of what is stored. You can see them in Windows under Control Panel > Credential Manager > Windows Credentials (entries named like `cloud:OpenAI.Jern OS`).

- If an older version left keys in `settings.json`, they are moved into the secret store the first time the app starts, and removed from the file.
- Removing a provider (or clearing its key) deletes its entry from the secret store.
- If the secret store is unavailable on a PC, keys stay in the settings file rather than being lost, and Settings says so. Use keys with a spending limit either way.
- Keys are held in memory while the app runs and are sent only to the provider they belong to. They are never shown in logs or in the audit list.
- Backups: copying `settings.json` to another PC does not copy the keys; enter them again there.

## Plugins

A plugin adds tools without writing any Rust. It is a folder with a `plugin.json` that describes tools, each one a command to run. Put plugin folders in the plugins folder (Settings > Plugins and tool servers > **Open plugins folder**), or use **Install from folder**. **Create example** writes a small working plugin called `hello` you can copy.

```json
{
  "name": "hello",
  "description": "A tiny example plugin.",
  "version": "1.0",
  "tools": [
    {
      "name": "greet",
      "description": "Say hello to someone by name",
      "args": { "name": "string" },
      "run": { "program": "./hello.ps1", "args": ["{name}"] },
      "timeout": 20
    }
  ]
}
```

- `args` lists the values the assistant must give. `{name}` in `run.args` is replaced by that value, and `{plugin_dir}` by the plugin's folder.
- A program starting with `./`, or a file that exists in the plugin folder, runs from there. Anything else (like `curl`) is looked up on PATH. A `.ps1` file runs through PowerShell.
- **Nothing runs through a shell**, so a value from the assistant can never become a second command. It can still be an odd argument for the program, so install only plugins you trust: a plugin runs programs with your permissions.
- The assistant sees each tool as `plugin__<plugin>__<tool>`. **Every call asks first and shows the exact command line**, unless you set that tool to Always allow in Tool permissions. Output is limited to 4000 characters and calls stop after the timeout (default 30 s, at most 120 s).
- Switch a plugin off with its checkbox (then Save settings). A plugin with a mistake in `plugin.json` is listed with the error instead of being loaded.

## Tool servers (MCP)

MCP (Model Context Protocol) is the standard way for programs to offer tools to an AI assistant: GitHub, web fetching, file access, databases and many more. Jern OS includes an MCP client. Add a server in Settings > Plugins and tool servers: pick a preset (filesystem, fetch, github) or Custom, fill in the program and arguments (one per line), add tokens under Environment (`KEY=value`, stored in the secret store), save, and press **Connect and list tools**.

- Servers are normally started with `npx` (needs Node.js) or `uvx` (needs uv). The first start can take a minute while it downloads. Check each server's own page for its current package name and arguments; the presets are starting points.
- **Low memory**: a server starts only when a tool is first used, and is stopped again after **two idle minutes**. Their tool lists are remembered on disk, so the assistant knows what is available without starting anything. Only the first 30 extra tools are described to the model, and tools from servers or plugins are available in Chat (not in Cowork's coding mode).
- The assistant sees tools as `mcp__<server>__<tool>`. Every call asks first (the approval sheet says which server and what it will be asked), unless you set that tool to Always allow. What a server returns is passed to the model as data, never as instructions, but a malicious server or a compromised website behind it could still try to steer the assistant, so add only servers you trust.
- **Servers on this PC** (a program, started over standard input and output) and **servers on the network** (MCP "Streamable HTTP": you enter the server's address) are both supported. For a network server leave *Program* empty and fill in *Address*. If it needs a login, add a header such as `Authorization: Bearer <token>`; header values go into the secret store like other keys. Network servers have no process to stop, but their session is ended after two idle minutes.
- If a network server answers 401 or 403 you will be told to add a token. The browser sign-in (OAuth) flow that some services use is **not supported**, nor is the older "HTTP + SSE" transport (servers announcing an `endpoint` event); use a server that offers Streamable HTTP, or a program run on this PC that connects to that service.
- Tools only. Not supported: servers that ask the assistant questions (sampling), and resources or prompts.
- Servers are stopped when Jern OS exits.

## What it can do (tools)

Runs automatically (safe): `browser_read`, `browser_scroll`, `browser_back`, `browser_close`, `system_info`, `datetime`, `list_dir`, `read_file`, `search_files`, `list_processes` (what is using your RAM), `remember`, `recall`, `volume`, `brightness`.

Asks you first: `open_app`, `open_url`, `write_file` (keeps a `.bak`), `copy_file`, `move_file`, `make_dir`, `trash` (Recycle Bin, never permanent), `clipboard_get`, `clipboard_set`, `screenshot` (saved to Pictures/Jern OS), `browser_open`, `browser_click`, `browser_type`, `look_at_screen`, `mouse_click`, `mouse_scroll`, `send_keys` (type or press keys in any window), `kill_process`, `power` (lock, sleep, restart, shutdown), `run_shell`.

Most of the Windows tools use PowerShell and need Windows. Examples to try: "What is using my memory?", "Turn the volume up", "Find my resume file on D:", "Take a screenshot", "Close Chrome", "Lock the PC", "Type hello in Notepad".

## Safety

Every tool has a risk level (`crates/agent-core/src/tools.rs`). Change any tool to Always allow, Ask each time, or Never in Settings. If you use voice a lot, set the ones you trust (for example `screenshot` or `open_app`) to Always allow so it does not ask every time. Every call is written to an audit log (SQLite, shown in Settings). Unanswered prompts auto-deny after 90 s.

Built-in guards: `trash` refuses drive roots and Windows/Program Files folders, `kill_process` refuses core Windows processes and Jern OS itself, `restart` and `shutdown` wait 30 seconds so you can cancel, and file and keyboard data is passed to PowerShell through environment variables so it cannot inject commands.

Known limits: API keys are stored as plain text in `settings.json` (move them to the Windows Credential Manager next); the `run_shell` blocklist is a rough guard, the approval prompt is the real protection; `send_keys` types into whatever window is focused unless you give a `target` window title.

## Layout

```
crates/agent-core   headless brain: providers, router, governor, tools, agent loop, memory
src-tauri           thin desktop shell: window, tray, commands
src                 Svelte UI: Chat and Cowork spaces, editor, explorer, setup wizard, approval sheet, settings
```

Tool calls use a plain text protocol (`<tool>{"name":"list_dir","args":{"path":"C:/"}}</tool>`) instead of provider-specific function calling, because 1B-class local models handle it more reliably.

## AI providers

Open **Settings > Cloud providers** and press a preset: OpenAI, Gemini, Groq, OpenRouter, DeepSeek, Mistral, Anthropic, LM Studio, or Custom (any OpenAI-compatible address). Paste the API key and check the model name (names change; use the one in your provider's model list).

- Add as many as you like. The one marked **Use first** is tried first; if it fails (no internet, quota, wrong key) the next one is tried, then the local model.
- Modes: **Automatic** (local when there is RAM, otherwise cloud), **Always local**, **Always cloud**.

## Voice

**Talk**: press the Talk button or **Ctrl+Alt+Space** (works even when the window is hidden in the tray). It listens until you stop speaking, turns your speech into text, and sends it.

**Speech engine** (Settings > Speech input):
- **Cloud Whisper**: easiest and uses no RAM. Pick an OpenAI-compatible provider that offers Whisper (OpenAI, Groq). Enter its speech model name.
- **Offline (whisper.cpp)**: download `whisper-cli.exe` from the whisper.cpp releases page and a small model such as `ggml-tiny.en.bin` (English) or `ggml-base.bin` (many languages) from the whisper.cpp model repository. Put them on your D: drive and paste the two paths into Settings. About 150 to 300 MB of RAM is used only while transcribing.

**Wake word ("Hey Jern")**: tick **Wake word** in the Chat voice bar. Then say "Hey Jern" followed by your request in one breath ("Hey Jern, open Notepad"), or say "Hey Jern", wait for the two-note chime, and speak.

- It needs **Offline speech** (whisper.cpp), so your voice is never uploaded. The setup wizard can download it for you.
- How it stays light: a tiny volume detector (no AI model) waits for a short burst of speech, half a second to five seconds long. Only that one clip is checked by the offline speech engine. Longer speech, like a conversation or a video, is ignored. Clips are skipped while the assistant is talking, listening or busy.
- Expect a very small constant CPU cost while it listens, a brief spike each time a short phrase is checked (use the `tiny.en` model on a weak CPU), and the Windows microphone indicator staying on.
- If it mishears the name (for example writes "Jerk"), add that spelling to **Wake word spellings** in Settings > Speech input.
- It can wake a window that is hidden in the tray. Together with "start with Windows" from the setup wizard, the assistant is always one phrase away. Not tested while the window is hidden, so tell me if it does not hear you there.
- Use it in a quiet room or with a headset. Speakers can trigger it, so turn **Read aloud** volume down if it hears itself.

**Spoken replies** (the **Read aloud** box): uses the voices built into Windows, so no download and no extra RAM. Pick a voice and speed in Settings. Replies are spoken sentence by sentence while they are still being written.

**Hands-free**: after each spoken reply it listens again, so you can talk back and forth without touching the keyboard. If you say nothing for about 8 seconds it stops listening; press Talk to resume.

Troubleshooting: if the mic does nothing, check Windows Settings > Privacy > Microphone (allow desktop apps) and allow the prompt the first time. If the hotkey does nothing, another program may already use Ctrl+Alt+Space.

## Updates

**Settings > Updates**: enter the GitHub repository your installer is published to (`yourname/jern-os`). **Check now** compares its latest release with the version you are running. If a newer one exists, **Download and install** fetches the installer from that release, starts it, and closes Jern OS so the installer can replace it. Tick *Look for a newer version once a day* to see a banner at the top when one is available.

- Publish a release on GitHub whose tag is the version (for example `v0.2.0`) and attach the installer `.exe` that the "Build Windows installer" workflow produces. Bump `version` in `src-tauri/tauri.conf.json` and `package.json` for each release.
- The download must come from `https://github.com/<your repository>/releases/download/...`; anything else is refused.
- This is a simple updater, not a signed one: it trusts HTTPS and the repository you set. Use a repository you control and protect your GitHub account with two-factor sign-in.
- Code signing (so Windows SmartScreen does not warn people) needs a code signing certificate, which costs money and is tied to you or your company, so it cannot be set up for you. Once you have one, Tauri can sign the installer during the build (see the Tauri documentation, "Windows Code Signing") by adding the certificate details as secrets in the workflow. Until then, Windows may show "unknown publisher" for the installer.

## Tests and checks

- `cargo test -p agent-core` runs 28 small tests of the parts that are plain logic (word-search queries, git conflict detection, plugin command building, tool-server messages, version comparison, settings that must keep loading, safe-path rules, and a real notes database in a temporary file).
- On every push the **Check** workflow on GitHub does: build the interface, type-check Svelte and TypeScript (informational), run those tests, and check that the whole desktop app compiles. It is the quickest place to see a mistake: open the failed run and read the first red error. The **Build Windows installer** workflow then makes the installer.
- Locally: `npm run check` for the interface, `cargo test -p agent-core`, `cargo check --workspace` (run `npm run icons` once first).

## Status and what could come next

Everything in this README was written without being able to compile or run it in the place it was written, so the first build on GitHub may need small fixes (paste the error lines to get them). It has not been tested on real hardware.

Ideas that are not built yet:

1. OAuth sign-in for network tool servers, and a browser for finding plugins and servers
2. A signed update channel (needs a signing key you create)
3. Interface tests, and a Linux or macOS build
4. A recorded, replayable log of what the assistant did, with undo for file changes
