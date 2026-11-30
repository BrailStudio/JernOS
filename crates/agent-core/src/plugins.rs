//! Plugins: a folder with a plugin.json that describes tools, each one a command to run.
//! No code needs to be written in Rust, and nothing runs through a shell, so a value the model
//! passes can never turn into a second command (it can still be an odd argument to the program,
//! so install only plugins you trust). Every call asks first and shows the exact command line.
//!
//! plugin.json:
//!   { "name": "hello", "description": "...", "version": "1.0",
//!     "tools": [ { "name": "greet", "description": "Say hello",
//!                  "args": { "name": "string" },
//!                  "run": { "program": "./hello.ps1", "args": ["{name}"] },
//!                  "timeout": 20 } ] }
//! `{name}` is replaced by the value of that argument, and `{plugin_dir}` by the plugin's folder.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Mutex as StdMutex, OnceLock},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AgentError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginRun {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// argument name -> short type or hint
    #[serde(default)]
    pub args: BTreeMap<String, String>,
    pub run: PluginRun,
    #[serde(default)]
    pub timeout: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plugin {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub tools: Vec<PluginTool>,
    #[serde(skip)]
    pub dir: PathBuf,
}

static PLUGINS: OnceLock<StdMutex<(Vec<Plugin>, Vec<String>)>> = OnceLock::new();

fn store() -> &'static StdMutex<(Vec<Plugin>, Vec<String>)> {
    PLUGINS.get_or_init(|| StdMutex::new((Vec::new(), Vec::new())))
}

fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && !n.contains("__")
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn tool(msg: &str) -> AgentError {
    AgentError::Tool(msg.to_string())
}

fn parse_manifest(dir: &Path) -> std::result::Result<Plugin, String> {
    let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| format!("cannot read plugin.json ({e})"))?;
    let mut p: Plugin = serde_json::from_str(&text).map_err(|e| format!("plugin.json is not valid ({e})"))?;
    if !valid_name(&p.name) {
        return Err("the plugin name may only use letters, numbers, - and _ (no double underscore)".into());
    }
    for t in &p.tools {
        if !valid_name(&t.name) {
            return Err(format!("tool name '{}' may only use letters, numbers, - and _", t.name));
        }
        if t.run.program.trim().is_empty() {
            return Err(format!("tool '{}' has no program to run", t.name));
        }
    }
    p.dir = dir.to_path_buf();
    Ok(p)
}

/// Read every plugin folder. Returns how many loaded.
pub fn reload(root: &Path) -> usize {
    let mut plugins = Vec::new();
    let mut errors = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            let dir = e.path();
            if !dir.is_dir() || !dir.join("plugin.json").exists() {
                continue;
            }
            match parse_manifest(&dir) {
                Ok(p) => plugins.push(p),
                Err(m) => errors.push(format!("{}: {m}", e.file_name().to_string_lossy())),
            }
        }
    }
    plugins.sort_by(|a, b| a.name.cmp(&b.name));
    let n = plugins.len();
    if let Ok(mut g) = store().lock() {
        *g = (plugins, errors);
    }
    n
}

pub fn list_enabled(disabled: &[String]) -> Vec<Plugin> {
    store()
        .lock()
        .map(|g| g.0.iter().filter(|p| !disabled.contains(&p.name)).cloned().collect())
        .unwrap_or_default()
}

/// For the settings screen.
pub fn info(root: &Path, disabled: &[String]) -> Value {
    let (plugins, errors) = store().lock().map(|g| g.clone()).unwrap_or_default();
    json!({
        "dir": root.display().to_string(),
        "errors": errors,
        "plugins": plugins.iter().map(|p| json!({
            "name": p.name,
            "description": p.description,
            "version": p.version,
            "enabled": !disabled.contains(&p.name),
            "tools": p.tools.iter().map(|t| json!({ "name": t.name, "description": t.description })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

pub fn compact_args(t: &PluginTool) -> String {
    let parts: Vec<String> = t.args.iter().map(|(k, v)| format!("\"{k}\":\"{v}\"")).collect();
    format!("{{{}}}", parts.join(","))
}

fn value_text(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    Some(s.replace('\0', "").chars().take(2000).collect())
}

/// Work out the program and its arguments, with the model's values filled in.
fn command_line(p: &Plugin, t: &PluginTool, args: &Value) -> Result<(String, Vec<String>)> {
    let dir = p.dir.display().to_string();
    let mut vals: BTreeMap<String, String> = BTreeMap::new();
    for key in t.args.keys() {
        let v = args
            .get(key)
            .and_then(value_text)
            .ok_or_else(|| AgentError::Tool(format!("missing argument '{key}'")))?;
        vals.insert(key.clone(), v);
    }
    // single pass: a value that happens to contain "{other}" is never filled in again
    let fill = |tpl: &str| -> String {
        let mut out = tpl.replace("{plugin_dir}", &dir);
        for k in vals.keys() {
            out = out.replace(&format!("{{{k}}}"), &format!("\u{1}{k}\u{1}"));
        }
        for (k, v) in &vals {
            out = out.replace(&format!("\u{1}{k}\u{1}"), v);
        }
        out
    };

    let prog = fill(&t.run.program);
    let local = p.dir.join(&prog);
    let resolved = if prog.starts_with("./") || prog.starts_with(".\\") || local.is_file() {
        local.display().to_string()
    } else {
        prog
    };

    let mut argv: Vec<String> = Vec::new();
    let program = if resolved.to_lowercase().ends_with(".ps1") {
        argv.extend(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"].map(String::from));
        argv.push(resolved);
        "powershell".to_string()
    } else {
        resolved
    };
    for a in &t.run.args {
        argv.push(fill(a));
    }
    Ok((program, argv))
}

fn find(plugin: &str, tool_name: &str, disabled: &[String]) -> Result<(Plugin, PluginTool)> {
    let p = list_enabled(disabled)
        .into_iter()
        .find(|p| p.name == plugin)
        .ok_or_else(|| tool("that plugin is not installed or is switched off"))?;
    let t = p
        .tools
        .iter()
        .find(|t| t.name == tool_name)
        .cloned()
        .ok_or_else(|| tool("that plugin has no such tool"))?;
    Ok((p, t))
}

/// The exact command line, for the approval sheet.
pub fn describe(plugin: &str, tool_name: &str, args: &Value) -> Option<String> {
    let (p, t) = find(plugin, tool_name, &[]).ok()?;
    let (program, argv) = command_line(&p, &t, args).ok()?;
    let shown = format!("{program} {}", argv.join(" "));
    Some(format!("Plugin {plugin} will run: {}", shown.chars().take(300).collect::<String>()))
}

pub async fn call(disabled: &[String], plugin: &str, tool_name: &str, args: &Value) -> Result<String> {
    let (p, t) = find(plugin, tool_name, disabled)?;
    let (program, argv) = command_line(&p, &t, args)?;

    let mut c = tokio::process::Command::new(&program);
    c.args(&argv)
        .current_dir(&p.dir)
        .env("JERN_PLUGIN_DIR", &p.dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let secs = t.timeout.unwrap_or(30).clamp(1, 120);
    let out = tokio::time::timeout(Duration::from_secs(secs), c.output())
        .await
        .map_err(|_| AgentError::Tool(format!("the plugin tool timed out after {secs} s")))?
        .map_err(|e| AgentError::Tool(format!("could not run '{program}' ({e})")))?;

    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        text.push_str("\n[stderr]\n");
        text.push_str(&err);
    }
    let shown: String = text.chars().take(4000).collect();
    Ok(format!("exit={}\n{shown}", out.status.code().unwrap_or(-1)))
}

// ------------------------------------------------------------------ installing

fn copy_dir(src: &Path, dst: &Path, depth: usize, budget: &mut u64) -> std::io::Result<()> {
    if depth > 6 {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)?.flatten() {
        let from = e.path();
        let to = dst.join(e.file_name());
        let ft = e.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            copy_dir(&from, &to, depth + 1, budget)?;
        } else {
            let len = e.metadata()?.len();
            if len > *budget {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "the plugin folder is larger than 20 MB"));
            }
            *budget -= len;
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Copy a plugin folder into the plugins folder (replacing an older copy with the same name).
pub fn install_from(src: &Path, root: &Path) -> Result<String> {
    let p = parse_manifest(src).map_err(AgentError::Tool)?;
    std::fs::create_dir_all(root)?;
    let dest = root.join(&p.name);
    if dest.exists() {
        std::fs::remove_dir_all(&dest)?;
    }
    let mut budget: u64 = 20_000_000;
    copy_dir(src, &dest, 0, &mut budget)?;
    reload(root);
    Ok(p.name)
}

/// A small working example (Windows PowerShell).
pub fn create_example(root: &Path) -> Result<()> {
    let dir = root.join("hello");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("plugin.json"),
        r#"{
  "name": "hello",
  "description": "A tiny example plugin. Copy this folder and change it to make your own.",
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
"#,
    )?;
    std::fs::write(
        dir.join("hello.ps1"),
        "param([string]$Name)\r\nWrite-Output (\"Hello, \" + $Name + \"! This came from the hello plugin.\")\r\n",
    )?;
    reload(root);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Plugin, PluginTool) {
        let t = PluginTool {
            name: "greet".into(),
            description: String::new(),
            args: BTreeMap::from([("name".to_string(), "string".to_string())]),
            run: PluginRun { program: "curl".into(), args: vec!["-s".into(), "https://x/{name}".into()] },
            timeout: None,
        };
        let p = Plugin {
            name: "p".into(),
            description: String::new(),
            version: String::new(),
            tools: vec![t.clone()],
            dir: PathBuf::from("/plug"),
        };
        (p, t)
    }

    #[test]
    fn fills_in_values() {
        let (p, t) = sample();
        let (program, argv) = command_line(&p, &t, &json!({ "name": "bob" })).unwrap();
        assert_eq!(program, "curl");
        assert_eq!(argv, vec!["-s".to_string(), "https://x/bob".to_string()]);
    }

    #[test]
    fn a_value_is_never_filled_in_twice() {
        let (p, t) = sample();
        let (_, argv) = command_line(&p, &t, &json!({ "name": "{name}" })).unwrap();
        assert_eq!(argv[1], "https://x/{name}");
    }

    #[test]
    fn missing_values_are_an_error() {
        let (p, t) = sample();
        assert!(command_line(&p, &t, &json!({})).is_err());
    }

    #[test]
    fn powershell_scripts_run_through_powershell() {
        let (p, mut t) = sample();
        t.run.program = "./hello.ps1".into();
        let (program, argv) = command_line(&p, &t, &json!({ "name": "x" })).unwrap();
        assert_eq!(program, "powershell");
        assert_eq!(argv[0], "-NoProfile");
        assert!(argv[4].ends_with("hello.ps1"));
    }

    #[test]
    fn names_are_checked() {
        assert!(valid_name("hello-1"));
        assert!(!valid_name("a__b"));
        assert!(!valid_name(""));
        assert!(!valid_name("has space"));
    }
}
