use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex as StdMutex,
    },
    time::Duration,
};

use agent_core::{
    tool_list, Agent, AgentEvent, ApprovalRequest, AuditRow, Governor, Host, MemStatus, Memory,
    Message, Provider, Settings, ToolInfo,
};
use async_trait::async_trait;
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, State, WindowEvent,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tokio::sync::{oneshot, Mutex};

/// A running terminal: a pseudo-terminal (ConPTY on Windows) with a shell inside it.
struct Term {
    writer: Box<dyn std::io::Write + Send>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

type Pending = Arc<StdMutex<HashMap<String, oneshot::Sender<bool>>>>;

struct AppState {
    memory: Arc<Memory>,
    governor: Governor,
    settings: Mutex<Settings>,
    history: Mutex<Vec<Message>>,
    code_history: Mutex<Vec<Message>>,
    pending: Pending,
    /// Set by the Stop button or the Ctrl+Alt+X hotkey; the agent checks it between steps.
    cancel: Arc<AtomicBool>,
    term: StdMutex<Option<Term>>,
    settings_path: PathBuf,
    app_dir: PathBuf,
}

/// Bridges agent-core to the Tauri window.
struct TauriHost {
    app: AppHandle,
    pending: Pending,
    cancel: Arc<AtomicBool>,
}

#[async_trait]
impl Host for TauriHost {
    fn emit(&self, event: AgentEvent) {
        let _ = self.app.emit("agent-event", event);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    async fn approve(&self, req: ApprovalRequest) -> bool {
        let (tx, rx) = oneshot::channel();
        let id = req.id.clone();
        self.pending.lock().unwrap().insert(id.clone(), tx);
        let _ = self.app.emit("approval-request", &req);
        // No answer in 90 s counts as "deny".
        match tokio::time::timeout(Duration::from_secs(90), rx).await {
            Ok(Ok(allow)) => allow,
            _ => {
                self.pending.lock().unwrap().remove(&id);
                false
            }
        }
    }
}

// ------------------------------------------------------------- commands

#[tauri::command]
async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
    coding: bool,
) -> Result<(), String> {
    let settings = state.settings.lock().await.clone();
    let agent = Agent {
        governor: state.governor.clone(),
        memory: state.memory.clone(),
        settings,
    };
    state.cancel.store(false, Ordering::SeqCst);
    let host = TauriHost { app, pending: state.pending.clone(), cancel: state.cancel.clone() };
    // Chat and Cowork keep separate conversations.
    let mut history = if coding {
        state.code_history.lock().await
    } else {
        state.history.lock().await
    };
    if let Err(e) = agent.run(&mut history, text, coding, &host).await {
        host.emit(AgentEvent::Error { message: e.to_string() });
    }
    Ok(())
}

/// Stop whatever the assistant is doing: no more steps, and any open question is answered "deny".
fn stop_all(state: &AppState) {
    state.cancel.store(true, Ordering::SeqCst);
    if let Ok(mut map) = state.pending.lock() {
        for (_, tx) in map.drain() {
            let _ = tx.send(false);
        }
    }
}

#[tauri::command]
fn stop_run(state: State<'_, AppState>) {
    stop_all(&state);
}

#[tauri::command]
fn resolve_approval(state: State<'_, AppState>, id: String, allow: bool) {
    let tx = state.pending.lock().unwrap().remove(&id);
    if let Some(tx) = tx {
        let _ = tx.send(allow);
    }
}

#[tauri::command]
async fn clear_chat(state: State<'_, AppState>, coding: bool) -> Result<(), String> {
    if coding {
        state.code_history.lock().await.clear();
    } else {
        state.history.lock().await.clear();
    }
    Ok(())
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(state.settings.lock().await.clone())
}

#[tauri::command]
async fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    let mut settings = settings;
    // which secrets are in the OS secret store is tracked here, not by the screen
    settings.key_names = state.settings.lock().await.key_names.clone();
    persist(&state.settings_path, &mut settings)?;
    *state.settings.lock().await = settings;
    Ok(())
}

#[tauri::command]
fn mem_status() -> MemStatus {
    Governor::status()
}

#[tauri::command]
fn list_tools() -> Vec<ToolInfo> {
    tool_list()
}

#[tauri::command]
fn audit_log(state: State<'_, AppState>, limit: usize) -> Result<Vec<AuditRow>, String> {
    state.memory.recent_audit(limit).map_err(|e| e.to_string())
}

/// "Free RAM" button: ask Ollama to drop the model right now.
#[tauri::command]
async fn unload_model(state: State<'_, AppState>) -> Result<(), String> {
    let settings = state.settings.lock().await.clone();
    agent_core::router::local_provider(&settings).unload().await;
    Ok(())
}

/// Speech to text. The UI records a 16 kHz mono WAV and sends it here as base64.
#[tauri::command]
async fn transcribe(
    state: State<'_, AppState>,
    wav_b64: String,
    wake: bool,
) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let wav = STANDARD.decode(wav_b64.as_bytes()).map_err(|e| e.to_string())?;
    let settings = state.settings.lock().await.clone();
    agent_core::speech::transcribe(&settings, wav, &state.governor, wake)
        .await
        .map_err(|e| e.to_string())
}

/// Write settings.json. API keys and tokens go to the OS secret store (Windows Credential
/// Manager) and are left out of the file.
fn persist(path: &PathBuf, s: &mut Settings) -> Result<(), String> {
    let old = s.key_names.clone();
    let disk = agent_core::secrets::store_and_strip(s, &old);
    s.key_names = disk.key_names.clone();
    let json = serde_json::to_string_pretty(&disk).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

#[tauri::command]
fn default_data_dir() -> String {
    agent_core::setup::default_data_dir()
}

/// Setup wizard: download components into the chosen folder, make shortcuts.
#[tauri::command]
async fn run_setup(
    app: AppHandle,
    state: State<'_, AppState>,
    opts: agent_core::setup::SetupOptions,
) -> Result<agent_core::setup::SetupResult, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let url = state.settings.lock().await.ollama_url.clone();

    let mut sink = |p: agent_core::setup::Progress| {
        let _ = app.emit("setup-progress", p);
    };
    let res = agent_core::setup::run_setup(&opts, &url, &exe, &mut sink)
        .await
        .map_err(|e| e.to_string())?;

    let mut s = state.settings.lock().await;
    s.data_dir = opts.data_dir.trim().to_string();
    s.setup_done = true;
    if !res.ollama_model.is_empty() {
        s.ollama_model = res.ollama_model.clone();
    }
    if !res.embed_model.is_empty() && s.embed_mode == "off" {
        s.embed_mode = "local".into();
        s.embed_model = res.embed_model.clone();
    }
    if !res.whisper_path.is_empty() {
        s.whisper_path = res.whisper_path.clone();
        s.whisper_model = res.whisper_model.clone();
        if s.stt_mode == "off" {
            s.stt_mode = "local".into();
        }
    }
    persist(&state.settings_path, &mut s)?;
    Ok(res)
}

#[tauri::command]
async fn run_uninstall(
    state: State<'_, AppState>,
    opts: agent_core::setup::UninstallOptions,
) -> Result<Vec<String>, String> {
    let dir = state.settings.lock().await.data_dir.clone();
    let done = agent_core::setup::run_uninstall(&opts, &dir)
        .await
        .map_err(|e| e.to_string())?;
    if opts.delete_components {
        let mut s = state.settings.lock().await;
        s.data_dir.clear();
        s.whisper_path.clear();
        s.whisper_model.clear();
        if s.stt_mode == "local" {
            s.stt_mode = "off".into();
        }
        persist(&state.settings_path, &mut s)?;
    }
    Ok(done)
}

/// Opens the Windows uninstaller that the installer placed next to the app.
#[tauri::command]
fn open_uninstaller() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let un = exe
        .parent()
        .map(|p| p.join("uninstall.exe"))
        .filter(|p| p.exists())
        .ok_or("The uninstaller was not found. Use Windows Settings > Apps > Jern OS.")?;
    std::process::Command::new(un).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Bring the window to the front (used when the wake word is heard while it is in the tray).
#[tauri::command]
fn show_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

// ----- Updates

#[tauri::command]
async fn update_check(app: AppHandle, state: State<'_, AppState>) -> Result<agent_core::update::UpdateInfo, String> {
    let repo = state.settings.lock().await.update_repo.clone();
    let current = app.package_info().version.to_string();
    agent_core::update::check(&repo, &current).await.map_err(|e| e.to_string())
}

/// Download the installer, start it, and close this app so the installer can replace it.
#[tauri::command]
async fn update_install(app: AppHandle, state: State<'_, AppState>, url: String) -> Result<(), String> {
    let repo = state.settings.lock().await.update_repo.clone();
    let mut sink = |p: agent_core::setup::Progress| {
        let _ = app.emit("update-progress", p);
    };
    agent_core::update::install(&repo, &url, &mut sink).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    app.exit(0);
    Ok(())
}

// ----- Plugins, tool servers (MCP) and the secret store

fn plugins_root(state: &AppState, s: &Settings) -> PathBuf {
    if s.plugins_dir.trim().is_empty() {
        state.app_dir.join("plugins")
    } else {
        PathBuf::from(s.plugins_dir.trim())
    }
}

#[tauri::command]
async fn list_ext_tools(state: State<'_, AppState>) -> Result<Vec<agent_core::ext::ExtTool>, String> {
    let s = state.settings.lock().await.clone();
    Ok(agent_core::ext::tools(&s))
}

#[tauri::command]
async fn plugins_info(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let s = state.settings.lock().await.clone();
    Ok(agent_core::plugins::info(&plugins_root(&state, &s), &s.plugins_disabled))
}

#[tauri::command]
async fn plugins_reload(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let s = state.settings.lock().await.clone();
    let root = plugins_root(&state, &s);
    agent_core::plugins::reload(&root);
    Ok(agent_core::plugins::info(&root, &s.plugins_disabled))
}

#[tauri::command]
async fn plugins_install(state: State<'_, AppState>, path: String) -> Result<String, String> {
    let s = state.settings.lock().await.clone();
    agent_core::plugins::install_from(std::path::Path::new(&path), &plugins_root(&state, &s))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn plugins_example(state: State<'_, AppState>) -> Result<(), String> {
    let s = state.settings.lock().await.clone();
    agent_core::plugins::create_example(&plugins_root(&state, &s)).map_err(|e| e.to_string())
}

#[tauri::command]
async fn plugins_open_folder(state: State<'_, AppState>) -> Result<(), String> {
    let s = state.settings.lock().await.clone();
    let root = plugins_root(&state, &s);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut c = if cfg!(windows) {
        std::process::Command::new("explorer")
    } else {
        std::process::Command::new("xdg-open")
    };
    c.arg(&root).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Start a tool server, list its tools and remember them. Save settings first so it is known.
#[tauri::command]
async fn mcp_refresh(state: State<'_, AppState>, name: String) -> Result<Vec<agent_core::mcp::McpTool>, String> {
    let s = state.settings.lock().await.clone();
    let srv = s
        .mcp_servers
        .iter()
        .find(|m| m.name == name)
        .ok_or("That tool server is not saved yet. Press Save settings first.")?;
    agent_core::mcp::refresh(srv).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn mcp_stop(name: String) -> Result<(), String> {
    agent_core::mcp::stop(&name).await;
    agent_core::mcp::forget(&name);
    Ok(())
}

#[tauri::command]
fn secrets_status() -> serde_json::Value {
    serde_json::json!({
        "available": agent_core::secrets::available(),
        "store": agent_core::secrets::store_name()
    })
}

// ----- Memory notes

#[tauri::command]
async fn notes_list(
    state: State<'_, AppState>,
    query: Option<String>,
    limit: usize,
) -> Result<Vec<agent_core::NoteRow>, String> {
    let s = state.settings.lock().await.clone();
    state
        .memory
        .list_notes(query.as_deref(), limit, &agent_core::embed::key(&s))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn notes_add(state: State<'_, AppState>, text: String) -> Result<String, String> {
    let s = state.settings.lock().await.clone();
    agent_core::embed::remember(&s, &state.memory, &text).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn notes_delete(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.memory.delete_note(id).map_err(|e| e.to_string())
}

/// Give every note a meaning-search vector (after turning it on or changing the model).
#[tauri::command]
async fn notes_reindex(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let s = state.settings.lock().await.clone();
    let (done, left) = agent_core::embed::reindex(&s, &state.memory).await.map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "indexed": done, "remaining": left }))
}

// ----- Git panel and one-shot questions

#[tauri::command]
async fn git_cmd(
    state: State<'_, AppState>,
    op: String,
    args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let s = state.settings.lock().await.clone();
    agent_core::git::dispatch(&s, &state.memory, &op, &args)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn ask_once(state: State<'_, AppState>, system: String, prompt: String) -> Result<String, String> {
    let s = state.settings.lock().await.clone();
    agent_core::agent::ask_once(&s, &state.governor, &system, &prompt)
        .await
        .map_err(|e| e.to_string())
}

// ----- Cowork terminal

fn close_term(state: &AppState) {
    if let Ok(mut g) = state.term.lock() {
        if let Some(mut t) = g.take() {
            let _ = t.child.kill();
        }
    }
}

/// Start (or restart) the terminal in the project folder. Output is streamed to the UI as base64.
#[tauri::command]
async fn term_open(
    app: AppHandle,
    state: State<'_, AppState>,
    cols: u16,
    rows: u16,
    shell: String,
) -> Result<(), String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    use std::io::Read;

    close_term(&state);
    let cwd = state.settings.lock().await.workspace.clone();

    let pair = native_pty_system()
        .openpty(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 })
        .map_err(|e| e.to_string())?;

    let mut cmd = if cfg!(windows) {
        if shell == "powershell" {
            let mut c = CommandBuilder::new("powershell.exe");
            c.arg("-NoLogo");
            c
        } else {
            CommandBuilder::new("cmd.exe") // much lighter than PowerShell
        }
    } else {
        CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "sh".into()))
    };
    if !cwd.trim().is_empty() && std::path::Path::new(&cwd).is_dir() {
        cmd.cwd(&cwd);
    }
    cmd.env("TERM", "xterm-256color");

    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave); // so the reader ends when the shell exits
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

    let handle = app.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let _ = handle.emit("term-data", STANDARD.encode(&buf[..n]));
                }
            }
        }
        let _ = handle.emit("term-exit", ());
    });

    if let Ok(mut g) = state.term.lock() {
        *g = Some(Term { writer, master: pair.master, child });
    }
    Ok(())
}

#[tauri::command]
fn term_write(state: State<'_, AppState>, data: String) {
    if let Ok(mut g) = state.term.lock() {
        if let Some(t) = g.as_mut() {
            let _ = t.writer.write_all(data.as_bytes());
            let _ = t.writer.flush();
        }
    }
}

#[tauri::command]
fn term_resize(state: State<'_, AppState>, cols: u16, rows: u16) {
    use portable_pty::PtySize;
    if let Ok(g) = state.term.lock() {
        if let Some(t) = g.as_ref() {
            let _ = t.master.resize(PtySize {
                rows: rows.max(2),
                cols: cols.max(10),
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }
}

#[tauri::command]
fn term_close(state: State<'_, AppState>) {
    close_term(&state);
}

// ----- Cowork editor: files inside the project folder only

#[tauri::command]
async fn fs_list(
    state: State<'_, AppState>,
    path: String,
) -> Result<Vec<agent_core::workspace::FsEntry>, String> {
    let s = state.settings.lock().await.clone();
    agent_core::workspace::list(&s, &path).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn fs_read(state: State<'_, AppState>, path: String) -> Result<String, String> {
    let s = state.settings.lock().await.clone();
    agent_core::workspace::read(&s, &path).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn fs_write(state: State<'_, AppState>, path: String, content: String) -> Result<(), String> {
    let s = state.settings.lock().await.clone();
    agent_core::workspace::write(&s, &path, &content).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn fs_create(state: State<'_, AppState>, path: String, is_dir: bool) -> Result<(), String> {
    let s = state.settings.lock().await.clone();
    agent_core::workspace::create(&s, &path, is_dir).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn fs_trash(state: State<'_, AppState>, path: String) -> Result<String, String> {
    let s = state.settings.lock().await.clone();
    agent_core::workspace::trash(&s, &state.memory, &path).await.map_err(|e| e.to_string())
}

/// Output panel: run a command in the project folder.
#[tauri::command]
async fn run_command(state: State<'_, AppState>, command: String) -> Result<String, String> {
    let s = state.settings.lock().await.clone();
    agent_core::workspace::run(&s, &state.memory, &command).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_in_vscode(state: State<'_, AppState>) -> Result<(), String> {
    let ws = state.settings.lock().await.workspace.clone();
    if ws.trim().is_empty() {
        return Err("Choose a project folder first.".into());
    }
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "code", "."]);
        c
    } else {
        let mut c = std::process::Command::new("code");
        c.arg(".");
        c
    };
    c.current_dir(&ws);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.spawn().map_err(|e| format!("Could not start VS Code ({e}). Is it installed?"))?;
    Ok(())
}

// ------------------------------------------------------------------ app

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            fs::create_dir_all(&dir)?;

            let settings_path = dir.join("settings.json");
            let mut settings: Settings = fs::read_to_string(&settings_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            // keys live in the OS secret store; this also moves keys an older version left in the file
            agent_core::secrets::fill(&mut settings);
            let _ = persist(&settings_path, &mut settings);

            // plugins and tool servers
            let plugins_root = if settings.plugins_dir.trim().is_empty() {
                dir.join("plugins")
            } else {
                PathBuf::from(settings.plugins_dir.trim())
            };
            agent_core::plugins::reload(&plugins_root);
            agent_core::mcp::init(dir.join("mcp-tools.json"));
            let memory = Arc::new(Memory::open(&dir.join("memory.db"))?);

            app.manage(AppState {
                memory,
                governor: Governor::new(),
                settings: Mutex::new(settings),
                history: Mutex::new(Vec::new()),
                code_history: Mutex::new(Vec::new()),
                pending: Arc::new(StdMutex::new(HashMap::new())),
                cancel: Arc::new(AtomicBool::new(false)),
                term: StdMutex::new(None),
                settings_path,
                app_dir: dir.clone(),
            });

            // Started by "start with Windows": stay in the tray.
            if std::env::args().any(|a| a == "--hidden") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }

            // Tray: closing the window hides it, the assistant keeps running.
            let show = MenuItem::with_id(app, "show", "Show Jern OS", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::new().menu(&menu).on_menu_event(|app, ev| {
                match ev.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                }
            });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            // Global hotkey: Ctrl+Alt+Space starts/stops talking from anywhere.
            let talk = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);
            let talk_for_handler = talk.clone();
            // Ctrl+Alt+X: emergency stop for anything the assistant is doing.
            let stop = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyX);
            let stop_for_handler = stop.clone();
            app.handle().plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(move |app, shortcut, event| {
                        if shortcut == &stop_for_handler && event.state() == ShortcutState::Pressed {
                            stop_all(&app.state::<AppState>());
                            let _ = app.emit("stop-all", ());
                        } else if shortcut == &talk_for_handler && event.state() == ShortcutState::Pressed {
                            if let Some(w) = app.get_webview_window("main") {
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                            let _ = app.emit("talk-toggle", ());
                        }
                    })
                    .build(),
            )?;
            // If another program already owns the shortcut, just skip it.
            let _ = app.global_shortcut().register(talk);
            let _ = app.global_shortcut().register(stop);

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            send_message,
            resolve_approval,
            clear_chat,
            get_settings,
            save_settings,
            mem_status,
            list_tools,
            audit_log,
            unload_model,
            transcribe,
            stop_run,
            default_data_dir,
            run_setup,
            run_uninstall,
            open_uninstaller,
            fs_list,
            fs_read,
            fs_write,
            fs_create,
            fs_trash,
            run_command,
            open_in_vscode,
            term_open,
            term_write,
            term_resize,
            term_close,
            show_window,
            git_cmd,
            ask_once,
            notes_list,
            notes_add,
            notes_delete,
            notes_reindex,
            list_ext_tools,
            plugins_info,
            plugins_reload,
            plugins_install,
            plugins_example,
            plugins_open_folder,
            mcp_refresh,
            mcp_stop,
            secrets_status,
            update_check,
            update_install
        ])
        .build(tauri::generate_context!())
        .expect("error while building Jern OS")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                agent_core::browser::shutdown(); // close the browser window we started
                agent_core::mcp::shutdown_all(); // stop tool servers
            }
        });
}
