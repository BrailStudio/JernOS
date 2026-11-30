use std::{collections::HashMap, sync::Mutex as StdMutex, time::Duration};

use serde::Serialize;
use serde_json::Value;
use sysinfo::{ProcessesToUpdate, System};

use crate::{
    error::{AgentError, Result},
    governor::Governor,
    memory::Memory,
    settings::Settings,
};

/// How a tool is gated by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// Runs automatically.
    Safe,
    /// Needs the user to approve each call.
    Ask,
    /// Never runs.
    Deny,
}

pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub args: &'static str,
    pub risk: Risk,
    /// True for Code mode tools (listed to the model only in Code mode).
    pub code: bool,
}

const fn t(name: &'static str, args: &'static str, description: &'static str, risk: Risk) -> ToolSpec {
    ToolSpec { name, description, args, risk, code: false }
}

const fn c(name: &'static str, args: &'static str, description: &'static str, risk: Risk) -> ToolSpec {
    ToolSpec { name, description, args, risk, code: true }
}

pub const TOOLS: &[ToolSpec] = &[
    // --- looking around (safe)
    t("system_info", "{}", "OS name and free memory", Risk::Safe),
    t("datetime", "{}", "Current date and time", Risk::Safe),
    t("list_dir", r#"{"path":"string"}"#, "List files in a folder", Risk::Safe),
    t("read_file", r#"{"path":"string"}"#, "Read the first 8 KB of a text file", Risk::Safe),
    t("search_files", r#"{"root":"string","query":"string"}"#, "Find files by name under a folder", Risk::Safe),
    t("list_processes", "{}", "Programs using the most memory", Risk::Safe),
    t("remember", r#"{"text":"string"}"#, "Save a note to long-term memory", Risk::Safe),
    t("recall", r#"{"query":"string"}"#, "Search saved notes", Risk::Safe),
    // --- small adjustments (safe)
    t("volume", r#"{"action":"up|down|mute","steps":5}"#, "Change the speaker volume (each step is about 2%)", Risk::Safe),
    t("brightness", r#"{"percent":50}"#, "Set screen brightness (laptops)", Risk::Safe),
    // --- changes things (asks first)
    t("open_app", r#"{"name":"string"}"#, "Launch an application by name", Risk::Ask),
    t("open_url", r#"{"url":"string"}"#, "Open an http(s) link in the browser", Risk::Ask),
    t("write_file", r#"{"path":"string","content":"string"}"#, "Write a text file (keeps a .bak of the old one)", Risk::Ask),
    t("copy_file", r#"{"from":"string","to":"string"}"#, "Copy one file", Risk::Ask),
    t("move_file", r#"{"from":"string","to":"string"}"#, "Move or rename one file", Risk::Ask),
    t("make_dir", r#"{"path":"string"}"#, "Create a folder", Risk::Ask),
    t("trash", r#"{"path":"string"}"#, "Move a file or folder to the Recycle Bin", Risk::Ask),
    t("clipboard_get", "{}", "Read the clipboard text", Risk::Ask),
    t("clipboard_set", r#"{"text":"string"}"#, "Put text on the clipboard", Risk::Ask),
    t("screenshot", "{}", "Save a screenshot to Pictures/Jern OS", Risk::Ask),
    t("look_at_screen", "{}", "Take a screenshot and look at it (the image goes to your cloud AI provider)", Risk::Ask),
    t("mouse_click", r#"{"x":100,"y":200,"button":"left|right","double":false}"#, "Click at a spot in the last screenshot (use screenshot pixels)", Risk::Ask),
    t("mouse_scroll", r#"{"amount":-3}"#, "Scroll the mouse wheel (negative scrolls down)", Risk::Ask),
    t("browser_open", r#"{"url":"https://..."}"#, "Open a web page in the Jern browser window and read it", Risk::Ask),
    t("browser_read", "{}", "Read the current page: text plus numbered buttons, links and fields", Risk::Safe),
    t("browser_click", r#"{"id":5}"#, "Click an element by its number from the last read", Risk::Ask),
    t("browser_type", r#"{"id":3,"text":"...","submit":false}"#, "Type into a field (never passwords); submit presses Enter", Risk::Ask),
    t("browser_scroll", r#"{"amount":3}"#, "Scroll the page by screens (negative scrolls up)", Risk::Safe),
    t("browser_back", "{}", "Go back one page", Risk::Safe),
    t("browser_close", "{}", "Close the Jern browser window", Risk::Safe),
    t("send_keys", r#"{"keys":"string","target":"window title (optional)"}"#, "Type or press keys in a window. SendKeys syntax: ^c is Ctrl+C, {ENTER} is Enter", Risk::Ask),
    t("kill_process", r#"{"name":"chrome.exe"}"#, "Close a program by name or pid", Risk::Ask),
    t("power", r#"{"action":"lock|sleep|restart|shutdown|cancel"}"#, "Lock, sleep, restart or shut down (restart and shutdown wait 30 s; cancel stops them)", Risk::Ask),
    t("run_shell", r#"{"command":"string"}"#, "Run a shell command (20 s limit)", Risk::Ask),
    // --- Code mode (paths are relative to the project folder)
    c("code_tree", r#"{"path":"folder (optional)"}"#, "List the project files", Risk::Safe),
    c("code_read", r#"{"path":"file","start":1,"end":200}"#, "Read a project file (start and end lines are optional)", Risk::Safe),
    c("code_search", r#"{"query":"text"}"#, "Search all project files for text", Risk::Safe),
    c("code_write", r#"{"path":"file","content":"string"}"#, "Create a new file or overwrite one", Risk::Ask),
    c("code_edit", r#"{"path":"file","old":"exact text","new":"replacement"}"#, "Replace exact text in a file (old must match once)", Risk::Ask),
    c("code_run", r#"{"command":"string"}"#, "Run a command in the project folder: tests, build, git", Risk::Ask),
];

#[derive(Debug, Clone, Serialize)]
pub struct ToolInfo {
    pub name: &'static str,
    pub description: &'static str,
    pub risk: Risk,
}

pub fn tool_list() -> Vec<ToolInfo> {
    TOOLS
        .iter()
        .map(|t| ToolInfo { name: t.name, description: t.description, risk: t.risk })
        .collect()
}

/// A plain-words description of what a tool call will do (shown in the approval sheet).
pub fn describe(name: &str, args: &Value) -> Option<String> {
    crate::browser::describe(name, args).or_else(|| crate::ext::describe(name, args))
}

pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.name == name)
}

/// Compact tool list for the system prompt (kept short to save context on small models).
pub fn prompt_block(coding: bool) -> String {
    TOOLS
        .iter()
        .filter(|t| t.code == coding)
        .map(|t| format!("- {} {} : {}", t.name, t.args, t.description))
        .collect::<Vec<_>>()
        .join("\n")
}

// ------------------------------------------------------------------ helpers

fn arg(args: &Value, key: &str) -> Result<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| AgentError::Tool(format!("missing text argument '{key}'")))
}

fn arg_opt(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string()).filter(|s| !s.is_empty())
}

fn arg_u64(args: &Value, key: &str) -> Option<u64> {
    args.get(key)
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n).collect();
        t.push_str("\n[truncated]");
        t
    }
}

/// Paths the assistant must never delete.
fn protected_path(p: &str) -> bool {
    let t = p.trim().trim_end_matches(|c| c == '\\' || c == '/').to_lowercase();
    t.len() <= 2
        || t.starts_with("c:\\windows")
        || t.starts_with("c:\\program files")
        || t.starts_with("c:\\programdata")
        || t == "c:\\users"
        || t.ends_with("\\appdata")
}

/// Very rough guard for run_shell. The real gate is the approval prompt.
const BLOCKED: &[&str] = &[
    "rm -rf /", "rm -rf ~", "mkfs", "diskpart", "format c:", "del /s", "rd /s", "rmdir /s",
    "shutdown", "reg delete", ":(){", "dd if=",
];

/// Run PowerShell. User data is passed through environment variables, never pasted
/// into the script text, so it cannot inject commands.
#[cfg(windows)]
pub(crate) async fn ps(script: &str, envs: &[(&str, String)]) -> Result<String> {
    let mut c = tokio::process::Command::new("powershell");
    use base64::Engine;
    let full = format!(
        "$ProgressPreference = 'SilentlyContinue'; $ErrorActionPreference = 'Stop'; \
         [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; {script}"
    );
    let bytes: Vec<u8> = full.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded]);
    for (k, v) in envs {
        c.env(k, v);
    }
    c.kill_on_drop(true);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let out = tokio::time::timeout(Duration::from_secs(20), c.output())
        .await
        .map_err(|_| AgentError::Tool("PowerShell timed out after 20 s".into()))??;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(AgentError::Tool(format!("PowerShell error: {}", clip(err.trim(), 300))));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(not(windows))]
pub(crate) async fn ps(_script: &str, _envs: &[(&str, String)]) -> Result<String> {
    Err(AgentError::Tool("This tool only works on Windows.".into()))
}

/// Run a program and wait for it.
pub(crate) async fn exec(program: &str, args: &[&str]) -> Result<String> {
    let mut c = tokio::process::Command::new(program);
    c.args(args);
    c.kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(Duration::from_secs(15), c.output())
        .await
        .map_err(|_| AgentError::Tool(format!("{program} timed out")))??;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = if err.trim().is_empty() { text } else { err.trim().to_string() };
        return Err(AgentError::Tool(format!("{program} failed: {}", clip(&msg, 200))));
    }
    Ok(text)
}

/// Start a program and do not wait for it.
fn fire(program: &str, args: &[&str]) -> Result<()> {
    let mut c = std::process::Command::new(program);
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.spawn()?;
    Ok(())
}

fn search(root: &str, q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(std::path::PathBuf::from(root), 0usize)];
    let mut scanned = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            scanned += 1;
            if scanned > 50_000 || out.len() >= 50 {
                return out;
            }
            let path = e.path();
            if e.file_name().to_string_lossy().to_lowercase().contains(q) {
                out.push(path.display().to_string());
            }
            if depth < 6 {
                if let Ok(ft) = e.file_type() {
                    if ft.is_dir() && !ft.is_symlink() {
                        stack.push((path, depth + 1));
                    }
                }
            }
        }
    }
    out
}

fn proc_summary() -> String {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut groups: HashMap<String, (u64, u32)> = HashMap::new();
    for (_, p) in sys.processes() {
        let e = groups.entry(p.name().to_string_lossy().into_owned()).or_insert((0, 0));
        e.0 += p.memory();
        e.1 += 1;
    }
    let mut v: Vec<(String, (u64, u32))> = groups.into_iter().collect();
    v.sort_by(|a, b| (b.1).0.cmp(&(a.1).0));
    v.truncate(15);
    v.iter()
        .map(|(n, (mem, count))| {
            let mb = mem / 1_048_576;
            if *count > 1 { format!("{n} x{count}: {mb} MB") } else { format!("{n}: {mb} MB") }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn kill_process(name: Option<String>, pid: Option<u64>) -> Result<String> {
    const PROTECTED: &[&str] = &[
        "system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "services.exe",
        "lsass.exe", "winlogon.exe", "svchost.exe", "dwm.exe",
    ];
    if name.is_none() && pid.is_none() {
        return Err(AgentError::Tool("give a program name or a pid".into()));
    }
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut closed = 0;
    for (p_id, p) in sys.processes() {
        let pname = p.name().to_string_lossy().to_lowercase();
        let hit = match (&name, pid) {
            (_, Some(id)) => p_id.as_u32() as u64 == id,
            (Some(n), None) => pname == n.to_lowercase(),
            _ => false,
        };
        if !hit {
            continue;
        }
        if PROTECTED.contains(&pname.as_str()) || pname.contains("jern") {
            return Err(AgentError::Tool(format!("{pname} is protected and was not closed")));
        }
        if p.kill() {
            closed += 1;
        }
    }
    if closed == 0 {
        Err(AgentError::Tool("no matching program was closed".into()))
    } else {
        Ok(format!("closed {closed} process(es)"))
    }
}


// ------------------------------------------------------------ screen vision and mouse

/// left, top, screen width, screen height, image width, image height of the last screenshot
static LAST_SHOT: StdMutex<[i64; 6]> = StdMutex::new([0; 6]);
/// A screenshot waiting to be attached to the next message to the model.
static PENDING_IMAGE: StdMutex<Option<String>> = StdMutex::new(None);

/// Taken by the agent loop right after a tool runs.
pub fn take_image() -> Option<String> {
    PENDING_IMAGE.lock().ok()?.take()
}

fn arg_f64(args: &Value, key: &str) -> Result<f64> {
    args.get(key)
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
        .ok_or_else(|| AgentError::Tool(format!("missing number argument '{key}'")))
}

/// Screenshot pixels -> real screen pixels.
fn to_screen(x: f64, y: f64) -> Result<(i64, i64)> {
    let g = *LAST_SHOT.lock().map_err(|_| AgentError::Tool("internal error".into()))?;
    if g[4] == 0 || g[5] == 0 {
        return Err(AgentError::Tool("No screenshot yet. Call look_at_screen first.".into()));
    }
    if x < 0.0 || y < 0.0 || x > g[4] as f64 || y > g[5] as f64 {
        return Err(AgentError::Tool(format!(
            "that spot is outside the screenshot ({}x{} pixels)",
            g[4], g[5]
        )));
    }
    let sx = g[0] + (x * g[2] as f64 / g[4] as f64).round() as i64;
    let sy = g[1] + (y * g[3] as f64 / g[5] as f64).round() as i64;
    Ok((sx, sy))
}

/// Makes this PowerShell process see real pixels (no Windows display scaling) and exposes mouse functions.
const WIN_API: &str = r#"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public class JernWin {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
}
'@
[JernWin]::SetProcessDPIAware() | Out-Null
"#;

const SHOT_PS: &str = r#"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
$w = [Math]::Min(1280, $b.Width)
$h = [int][Math]::Round($b.Height * $w / $b.Width)
$small = New-Object System.Drawing.Bitmap $bmp, $w, $h
$enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' } | Select-Object -First 1
$p = New-Object System.Drawing.Imaging.EncoderParameters 1
$p.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]70)
$ms = New-Object System.IO.MemoryStream
$small.Save($ms, $enc, $p)
(($b.Left, $b.Top, $b.Width, $b.Height, $w, $h) -join ',') + '|' + [Convert]::ToBase64String($ms.ToArray())
"#;

const CLICK_PS: &str = r#"
[JernWin]::SetCursorPos([int]$env:JERN_X, [int]$env:JERN_Y) | Out-Null
Start-Sleep -Milliseconds 80
1..[int]$env:JERN_N | ForEach-Object {
  [JernWin]::mouse_event([uint32]$env:JERN_DOWN, 0, 0, 0, [UIntPtr]::Zero)
  [JernWin]::mouse_event([uint32]$env:JERN_UP, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 60
}
'clicked'
"#;

const SCROLL_PS: &str = r#"
[JernWin]::mouse_event(2048, 0, 0, [uint32]$env:JERN_D, [UIntPtr]::Zero)
'scrolled'
"#;

// ------------------------------------------------------------ code mode helpers

pub(crate) const SKIP_DIRS: &[&str] = &[
    "node_modules", ".git", "target", "dist", "build", "__pycache__", ".venv", "venv", ".next", ".idea",
];

/// Resolve a path inside the project folder. Absolute paths and `..` are refused.
pub(crate) fn ws_path(s: &Settings, rel: &str) -> Result<std::path::PathBuf> {
    use std::path::{Component, Path};
    let ws = Path::new(s.workspace.trim());
    if s.workspace.trim().is_empty() || !ws.is_dir() {
        return Err(AgentError::Tool(
            "No project folder is set. Press the Code button in the header and choose a folder.".into(),
        ));
    }
    let rel = rel.trim().trim_start_matches(|c| c == '/' || c == '\\');
    let r = Path::new(rel);
    if r.components().any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir)) {
        return Err(AgentError::Tool("paths must stay inside the project folder".into()));
    }
    let full = ws.join(r);
    if let Ok(cws) = std::fs::canonicalize(ws) {
        let probe = if full.exists() {
            full.clone()
        } else {
            full.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| ws.to_path_buf())
        };
        if let Ok(c) = std::fs::canonicalize(&probe) {
            if !c.starts_with(&cws) {
                return Err(AgentError::Tool("paths must stay inside the project folder".into()));
            }
        }
    }
    Ok(full)
}

fn walk(root: &std::path::Path, dir: &std::path::Path, depth: usize, max: usize, out: &mut Vec<String>) {
    if out.len() >= 300 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= 300 {
            out.push("[truncated]".into());
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let rel = path.strip_prefix(root).unwrap_or(&path).display().to_string();
        if is_dir {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            out.push(format!("{rel}/"));
            if depth + 1 < max {
                walk(root, &path, depth + 1, max, out);
            }
        } else {
            out.push(rel);
        }
    }
}

fn grep(root: &std::path::Path, q: &str) -> Vec<String> {
    let ql = q.to_lowercase();
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) && !ft.is_symlink() {
                    stack.push(path);
                }
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if meta.len() > 1_000_000 {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let rel = path.strip_prefix(root).unwrap_or(&path).display().to_string();
            for (i, line) in text.lines().enumerate() {
                if line.to_lowercase().contains(&ql) {
                    let shown: String = line.trim().chars().take(160).collect();
                    out.push(format!("{rel}:{}: {shown}", i + 1));
                    if out.len() >= 50 {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Run a command inside the project folder.
async fn code_shell(cmd: &str, cwd: &std::path::Path) -> Result<String> {
    let low = cmd.to_lowercase();
    for bad in BLOCKED {
        if low.contains(bad) {
            return Err(AgentError::Tool(format!("blocked command pattern: {bad}")));
        }
    }
    let mut c = if cfg!(windows) {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", cmd]);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", cmd]);
        c
    };
    c.current_dir(cwd);
    c.kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);

    let out = tokio::time::timeout(Duration::from_secs(120), c.output())
        .await
        .map_err(|_| AgentError::Tool("command timed out after 120 s".into()))??;

    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        text.push_str("\n[stderr]\n");
        text.push_str(&err);
    }
    // keep the END of long output: build and test errors are usually last
    let chars: Vec<char> = text.chars().collect();
    let shown: String = if chars.len() > 6000 {
        let tail: String = chars[chars.len() - 6000..].iter().collect();
        format!("[output cut, showing the last 6000 characters]\n{tail}")
    } else {
        text
    };
    Ok(format!("exit={}\n{}", out.status.code().unwrap_or(-1), shown))
}

// ---------------------------------------------------------------------- run

pub async fn run(name: &str, args: &Value, mem: &Memory, s: &Settings) -> Result<String> {
    match name {
        // ---------------- looking around
        "system_info" => {
            let s = Governor::status();
            Ok(format!(
                "os={} free_ram_mb={} total_ram_mb={}",
                std::env::consts::OS,
                s.free_mb,
                s.total_mb
            ))
        }

        "datetime" => ps("Get-Date -Format 'dddd, d MMMM yyyy, HH:mm'", &[]).await,

        "list_dir" => {
            let p = arg(args, "path")?;
            let mut rd = tokio::fs::read_dir(&p).await?;
            let mut out: Vec<String> = Vec::new();
            while let Some(e) = rd.next_entry().await? {
                let is_dir = e.file_type().await.map(|t| t.is_dir()).unwrap_or(false);
                let mut n = e.file_name().to_string_lossy().into_owned();
                if is_dir {
                    n.push('/');
                }
                out.push(n);
                if out.len() >= 200 {
                    out.push("[truncated]".into());
                    break;
                }
            }
            out.sort();
            Ok(if out.is_empty() { "(empty folder)".into() } else { out.join("\n") })
        }

        "read_file" => {
            use tokio::io::AsyncReadExt;
            let p = arg(args, "path")?;
            let mut f = tokio::fs::File::open(&p).await?;
            let mut buf = vec![0u8; 8192];
            let n = f.read(&mut buf).await?;
            buf.truncate(n);
            Ok(String::from_utf8_lossy(&buf).into_owned())
        }

        "search_files" => {
            let root = arg(args, "root")?;
            let q = arg(args, "query")?.to_lowercase();
            let found = tokio::task::spawn_blocking(move || search(&root, &q))
                .await
                .map_err(|e| AgentError::Tool(e.to_string()))?;
            Ok(if found.is_empty() { "no matches".into() } else { found.join("\n") })
        }

        "list_processes" => Ok(proc_summary()),

        "remember" => crate::embed::remember(s, mem, &arg(args, "text")?).await,

        "recall" => {
            let hits = crate::embed::search(s, mem, &arg(args, "query")?, 5, false).await?;
            Ok(if hits.is_empty() {
                "no matching notes".into()
            } else {
                hits.iter().map(|h| format!("- {}", h.text)).collect::<Vec<_>>().join("\n")
            })
        }

        // ---------------- small adjustments
        "volume" => {
            let key = match arg(args, "action")?.as_str() {
                "up" => 175,
                "down" => 174,
                "mute" => 173,
                other => return Err(AgentError::Tool(format!("unknown volume action '{other}'"))),
            };
            let steps = arg_u64(args, "steps").unwrap_or(5).clamp(1, 50);
            ps(
                "$w = New-Object -ComObject WScript.Shell; \
                 1..[int]$env:JERN_STEPS | ForEach-Object { $w.SendKeys([char][int]$env:JERN_KEY) }; 'ok'",
                &[("JERN_KEY", key.to_string()), ("JERN_STEPS", steps.to_string())],
            )
            .await
        }

        "brightness" => {
            let pct = arg_u64(args, "percent")
                .ok_or_else(|| AgentError::Tool("missing number argument 'percent'".into()))?
                .min(100);
            ps(
                "(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightnessMethods).WmiSetBrightness(1, [int]$env:JERN_PCT) | Out-Null; 'ok'",
                &[("JERN_PCT", pct.to_string())],
            )
            .await
            .map_err(|e| AgentError::Tool(format!("{e}. Desktop monitors usually cannot be changed this way.")))
        }

        // ---------------- changes things
        "open_app" => {
            let n = arg(args, "name")?;
            if n.chars().any(|c| "&|<>^\"%\n\r".contains(c)) {
                return Err(AgentError::Tool("invalid app name".into()));
            }
            spawn_app(&n)?;
            Ok(format!("launched {n}"))
        }

        "open_url" => {
            let u = arg(args, "url")?;
            if !(u.starts_with("http://") || u.starts_with("https://")) {
                return Err(AgentError::Tool("only http and https links are allowed".into()));
            }
            spawn_url(&u)?;
            Ok(format!("opened {u}"))
        }

        "write_file" => {
            let p = arg(args, "path")?;
            let c = arg(args, "content")?;
            if let Some(parent) = std::path::Path::new(&p).parent() {
                if !parent.as_os_str().is_empty() {
                    tokio::fs::create_dir_all(parent).await?;
                }
            }
            if tokio::fs::try_exists(&p).await.unwrap_or(false) {
                let _ = tokio::fs::copy(&p, format!("{p}.bak")).await;
            }
            tokio::fs::write(&p, c.as_bytes()).await?;
            Ok(format!("wrote {} bytes to {}", c.len(), p))
        }

        "copy_file" => {
            let (a, b) = (arg(args, "from")?, arg(args, "to")?);
            if tokio::fs::metadata(&a).await?.is_dir() {
                return Err(AgentError::Tool("folders are not supported; copy files one at a time".into()));
            }
            tokio::fs::copy(&a, &b).await?;
            Ok(format!("copied to {b}"))
        }

        "move_file" => {
            let (a, b) = (arg(args, "from")?, arg(args, "to")?);
            if tokio::fs::rename(&a, &b).await.is_err() {
                // renaming fails across drives (C: to D:), so copy then delete
                if tokio::fs::metadata(&a).await?.is_dir() {
                    return Err(AgentError::Tool("could not move this folder".into()));
                }
                tokio::fs::copy(&a, &b).await?;
                tokio::fs::remove_file(&a).await?;
            }
            Ok(format!("moved to {b}"))
        }

        "make_dir" => {
            let p = arg(args, "path")?;
            tokio::fs::create_dir_all(&p).await?;
            Ok(format!("created {p}"))
        }

        "trash" => {
            let p = arg(args, "path")?;
            if protected_path(&p) {
                return Err(AgentError::Tool("that location is protected and cannot be deleted".into()));
            }
            ps(
                "Add-Type -AssemblyName Microsoft.VisualBasic; $p = $env:JERN_PATH; \
                 if (Test-Path -LiteralPath $p -PathType Container) { \
                   [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } \
                 elseif (Test-Path -LiteralPath $p) { \
                   [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } \
                 else { throw 'not found' }; 'moved to the Recycle Bin'",
                &[("JERN_PATH", p)],
            )
            .await
        }

        "clipboard_get" => {
            let t = ps("Get-Clipboard -Raw", &[]).await?;
            Ok(if t.is_empty() { "(clipboard is empty)".into() } else { clip(&t, 2000) })
        }

        "clipboard_set" => {
            let text = arg(args, "text")?;
            ps("Set-Clipboard -Value $env:JERN_TEXT; 'copied'", &[("JERN_TEXT", text)]).await
        }

        "screenshot" => {
            let path = ps(
                "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; \
                 $d = Join-Path ([Environment]::GetFolderPath('MyPictures')) 'Jern OS'; \
                 New-Item -ItemType Directory -Force -Path $d | Out-Null; \
                 $f = Join-Path $d ('shot-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.png'); \
                 $b = [System.Windows.Forms.SystemInformation]::VirtualScreen; \
                 $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height; \
                 $g = [System.Drawing.Graphics]::FromImage($bmp); \
                 $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size); \
                 $bmp.Save($f, [System.Drawing.Imaging.ImageFormat]::Png); \
                 $g.Dispose(); $bmp.Dispose(); $f",
                &[],
            )
            .await?;
            Ok(format!("saved screenshot to {path}"))
        }

        "send_keys" => {
            let keys = arg(args, "keys")?;
            let target = arg_opt(args, "target").unwrap_or_default();
            ps(
                "$w = New-Object -ComObject WScript.Shell; \
                 if ($env:JERN_TARGET) { if (-not $w.AppActivate($env:JERN_TARGET)) { throw 'window not found' }; Start-Sleep -Milliseconds 500 }; \
                 $w.SendKeys($env:JERN_KEYS); 'sent'",
                &[("JERN_KEYS", keys), ("JERN_TARGET", target)],
            )
            .await
        }

        "kill_process" => {
            let name = arg_opt(args, "name");
            let pid = arg_u64(args, "pid");
            tokio::task::spawn_blocking(move || kill_process(name, pid))
                .await
                .map_err(|e| AgentError::Tool(e.to_string()))?
        }

        "power" => match arg(args, "action")?.as_str() {
            "lock" => {
                exec("rundll32.exe", &["user32.dll,LockWorkStation"]).await?;
                Ok("locked".into())
            }
            "sleep" => {
                fire("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"])?;
                Ok("going to sleep".into())
            }
            "restart" => {
                exec("shutdown", &["/r", "/t", "30"]).await?;
                Ok("restarting in 30 seconds; use the power tool with action cancel to stop it".into())
            }
            "shutdown" => {
                exec("shutdown", &["/s", "/t", "30"]).await?;
                Ok("shutting down in 30 seconds; use the power tool with action cancel to stop it".into())
            }
            "cancel" => {
                exec("shutdown", &["/a"]).await?;
                Ok("cancelled".into())
            }
            other => Err(AgentError::Tool(format!("unknown power action '{other}'"))),
        },

        "run_shell" => {
            let cmd = arg(args, "command")?;
            let low = cmd.to_lowercase();
            for bad in BLOCKED {
                if low.contains(bad) {
                    return Err(AgentError::Tool(format!("blocked command pattern: {bad}")));
                }
            }
            let mut c = if cfg!(windows) {
                let mut c = tokio::process::Command::new("cmd");
                c.args(["/C", cmd.as_str()]);
                c
            } else {
                let mut c = tokio::process::Command::new("sh");
                c.args(["-c", cmd.as_str()]);
                c
            };
            c.kill_on_drop(true);
            #[cfg(windows)]
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

            let out = tokio::time::timeout(Duration::from_secs(20), c.output())
                .await
                .map_err(|_| AgentError::Tool("command timed out after 20 s".into()))??;

            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            let err = String::from_utf8_lossy(&out.stderr);
            if !err.trim().is_empty() {
                text.push_str("\n[stderr]\n");
                text.push_str(&err);
            }
            Ok(format!("exit={}\n{}", out.status.code().unwrap_or(-1), clip(&text, 4000)))
        }

        // ---------------- browser (Edge or Chrome, through the DevTools Protocol)
        "browser_open" => crate::browser::open(s, &arg(args, "url")?).await,
        "browser_read" => crate::browser::read().await,
        "browser_click" => {
            let id = arg_u64(args, "id").ok_or_else(|| AgentError::Tool("missing number argument 'id'".into()))?;
            crate::browser::click(id).await
        }
        "browser_type" => {
            let id = arg_u64(args, "id").ok_or_else(|| AgentError::Tool("missing number argument 'id'".into()))?;
            let submit = args.get("submit").and_then(|v| v.as_bool()).unwrap_or(false);
            crate::browser::type_text(id, &arg(args, "text")?, submit).await
        }
        "browser_scroll" => crate::browser::scroll(arg_f64(args, "amount").unwrap_or(3.0)).await,
        "browser_back" => crate::browser::back().await,
        "browser_close" => crate::browser::close().await,

        // ---------------- screen vision and mouse
        "look_at_screen" => {
            if !s.cloud.iter().any(|c| c.enabled && !c.api_key.trim().is_empty()) {
                return Err(AgentError::Tool(
                    "Screen vision needs a cloud model that can read images. Add a provider with an API key in Settings.".into(),
                ));
            }
            let raw = ps(SHOT_PS, &[]).await?;
            let (geo, b64) = raw
                .trim()
                .split_once('|')
                .ok_or_else(|| AgentError::Tool("could not capture the screen".into()))?;
            let n: Vec<i64> = geo.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            if n.len() != 6 {
                return Err(AgentError::Tool("could not read the screen size".into()));
            }
            if let Ok(mut g) = LAST_SHOT.lock() {
                *g = [n[0], n[1], n[2], n[3], n[4], n[5]];
            }
            if let Ok(mut p) = PENDING_IMAGE.lock() {
                *p = Some(b64.trim().to_string());
            }
            Ok(format!(
                "Screenshot attached to the next message: {}x{} pixels (the real screen is {}x{}). Give mouse positions in screenshot pixels.",
                n[4], n[5], n[2], n[3]
            ))
        }

        "mouse_click" => {
            let (sx, sy) = to_screen(arg_f64(args, "x")?, arg_f64(args, "y")?)?;
            let right = arg_opt(args, "button").map(|b| b.eq_ignore_ascii_case("right")).unwrap_or(false);
            let double = args.get("double").and_then(|v| v.as_bool()).unwrap_or(false);
            let (down, up) = if right { (8u32, 16u32) } else { (2u32, 4u32) };
            let script = format!("{WIN_API}{CLICK_PS}");
            ps(
                &script,
                &[
                    ("JERN_X", sx.to_string()),
                    ("JERN_Y", sy.to_string()),
                    ("JERN_N", if double { "2".into() } else { "1".into() }),
                    ("JERN_DOWN", down.to_string()),
                    ("JERN_UP", up.to_string()),
                ],
            )
            .await
        }

        "mouse_scroll" => {
            let amount = arg_f64(args, "amount")?.clamp(-30.0, 30.0).round() as i32;
            let delta = (amount * 120) as u32; // two's complement, as the Windows API expects
            let script = format!("{WIN_API}{SCROLL_PS}");
            ps(&script, &[("JERN_D", delta.to_string())]).await
        }

        // ---------------- Code mode
        "code_tree" => {
            let rel = arg_opt(args, "path").unwrap_or_default();
            let root = ws_path(s, "")?;
            let start = ws_path(s, &rel)?;
            let list = tokio::task::spawn_blocking(move || {
                let mut out = Vec::new();
                walk(&root, &start, 0, 4, &mut out);
                out
            })
            .await
            .map_err(|e| AgentError::Tool(e.to_string()))?;
            Ok(if list.is_empty() { "(empty)".into() } else { list.join("\n") })
        }

        "code_read" => {
            let rel = arg(args, "path")?;
            let p = ws_path(s, &rel)?;
            let meta = tokio::fs::metadata(&p).await?;
            if meta.len() > 1_000_000 {
                return Err(AgentError::Tool("that file is larger than 1 MB".into()));
            }
            let text = tokio::fs::read_to_string(&p)
                .await
                .map_err(|_| AgentError::Tool("not a UTF-8 text file".into()))?;
            let lines: Vec<&str> = text.lines().collect();
            let total = lines.len();
            let start = arg_u64(args, "start").unwrap_or(1).max(1) as usize;
            let end = arg_u64(args, "end").map(|e| e as usize).unwrap_or(start + 399).min(total);
            if start > total.max(1) {
                return Ok(format!("{rel} has only {total} lines"));
            }
            let body = lines[start - 1..end.max(start - 1)].join("\n");
            Ok(format!("{rel} (lines {start}-{end} of {total})\n{}", clip(&body, 20000)))
        }

        "code_search" => {
            let q = arg(args, "query")?;
            let root = ws_path(s, "")?;
            let hits = tokio::task::spawn_blocking(move || grep(&root, &q))
                .await
                .map_err(|e| AgentError::Tool(e.to_string()))?;
            Ok(if hits.is_empty() { "no matches".into() } else { hits.join("\n") })
        }

        "code_write" => {
            let rel = arg(args, "path")?;
            let content = arg(args, "content")?;
            let p = ws_path(s, &rel)?;
            if let Some(parent) = p.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let existed = tokio::fs::try_exists(&p).await.unwrap_or(false);
            tokio::fs::write(&p, content.as_bytes()).await?;
            Ok(format!(
                "{} {rel} ({} bytes)",
                if existed { "overwrote" } else { "created" },
                content.len()
            ))
        }

        "code_edit" => {
            let rel = arg(args, "path")?;
            let old = arg(args, "old")?;
            let new = arg(args, "new")?;
            if old.is_empty() {
                return Err(AgentError::Tool("'old' must not be empty; use code_write for new files".into()));
            }
            let p = ws_path(s, &rel)?;
            let text = tokio::fs::read_to_string(&p)
                .await
                .map_err(|_| AgentError::Tool("could not read that file as text".into()))?;
            // files saved on Windows often use CRLF line endings
            let (old, new) = if text.contains("\r\n") {
                (
                    old.replace("\r\n", "\n").replace('\n', "\r\n"),
                    new.replace("\r\n", "\n").replace('\n', "\r\n"),
                )
            } else {
                (old, new)
            };
            let n = text.matches(old.as_str()).count();
            if n == 0 {
                return Err(AgentError::Tool(
                    "the old text was not found. Read the file again and copy it exactly.".into(),
                ));
            }
            if n > 1 {
                return Err(AgentError::Tool(format!(
                    "the old text appears {n} times. Include more surrounding lines so it matches once."
                )));
            }
            let updated = text.replacen(old.as_str(), new.as_str(), 1);
            tokio::fs::write(&p, updated.as_bytes()).await?;
            Ok(format!("edited {rel}"))
        }

        "code_run" => {
            let cmd = arg(args, "command")?;
            let cwd = ws_path(s, "")?;
            code_shell(&cmd, &cwd).await
        }

        other if crate::ext::is_ext(other) => crate::ext::call(s, other, args).await,
        other => Err(AgentError::Tool(format!("unknown tool '{other}'"))),
    }
}

fn spawn_app(n: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", n])
            .creation_flags(0x0800_0000)
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").args(["-a", n]).spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new(n).spawn()?;
    }
    Ok(())
}

fn spawn_url(u: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", u])
            .creation_flags(0x0800_0000)
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(u).spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(u).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn protects_important_folders() {
        assert!(protected_path("C:\\"));
        assert!(protected_path("c:\\Windows\\System32"));
        assert!(protected_path("C:\\Program Files\\App"));
        assert!(protected_path(""));
        assert!(!protected_path("D:\\projects\\my-app\\old.txt"));
    }

    #[test]
    fn reads_numbers_given_as_text_or_numbers() {
        assert_eq!(arg_u64(&json!({ "n": "5" }), "n"), Some(5));
        assert_eq!(arg_u64(&json!({ "n": 7 }), "n"), Some(7));
        assert_eq!(arg_u64(&json!({}), "n"), None);
    }

    #[test]
    fn every_tool_has_a_unique_name() {
        let mut names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
        names.sort();
        let before = names.len();
        names.dedup();
        assert_eq!(before, names.len());
    }
}
