//! First-run setup and uninstall helpers: download components to a folder the user chooses,
//! create or remove shortcuts, and clean up afterwards. Windows is the main target.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

use crate::{
    error::{AgentError, Result},
    tools::{exec, kill_process, ps},
};

// Download addresses. If one ever stops working, change it here.
const OLLAMA_INSTALLER_URL: &str = "https://ollama.com/download/OllamaSetup.exe";
const WHISPER_ZIP_URL: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/latest/download/whisper-bin-x64.zip";
const MODEL_EN: (&str, &str) = (
    "ggml-tiny.en.bin",
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin",
);
const MODEL_MULTI: (&str, &str) = (
    "ggml-base.bin",
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
);

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub step: String,
    pub text: String,
    pub percent: Option<u8>,
}

fn prog(step: &str, text: impl Into<String>, percent: Option<u8>) -> Progress {
    Progress { step: step.to_string(), text: text.into(), percent }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SetupOptions {
    pub data_dir: String,
    pub ollama: bool,
    pub ollama_model: String,
    /// Also download a tiny embedding model so memory search can understand meaning.
    pub embeddings: bool,
    pub whisper: bool,
    pub whisper_multilingual: bool,
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub autostart: bool,
}

impl Default for SetupOptions {
    fn default() -> Self {
        Self {
            data_dir: String::new(),
            ollama: false,
            ollama_model: "qwen2.5:1.5b".into(),
            embeddings: false,
            whisper: false,
            whisper_multilingual: false,
            desktop_shortcut: false,
            start_menu_shortcut: false,
            autostart: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SetupResult {
    pub ollama_model: String,
    pub embed_model: String,
    pub whisper_path: String,
    pub whisper_model: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UninstallOptions {
    pub shortcuts: bool,
    pub autostart: bool,
    pub delete_components: bool,
    pub uninstall_ollama: bool,
}

/// D:\JernOS when a D: drive exists, otherwise inside the user's local app folder.
pub fn default_data_dir() -> String {
    if cfg!(windows) {
        if Path::new("D:\\").exists() {
            return "D:\\JernOS".into();
        }
        let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| "C:\\".into());
        return format!("{}\\JernOS", base.trim_end_matches('\\'));
    }
    format!("{}/jern-os", std::env::var("HOME").unwrap_or_default())
}

fn client(read_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(read_secs))
        .build()
        .unwrap_or_default()
}

/// Download a file with progress. Writes to a .part file first.
pub(crate) async fn download(
    url: &str,
    dest: &Path,
    step: &str,
    label: &str,
    on: &mut (dyn FnMut(Progress) + Send),
) -> Result<()> {
    let resp = client(60).get(url).send().await?;
    if !resp.status().is_success() {
        return Err(AgentError::Tool(format!(
            "download failed ({}) for {url}. The address may have changed.",
            resp.status()
        )));
    }
    let total = resp.content_length();
    let tmp = dest.with_extension("part");
    let mut f = tokio::fs::File::create(&tmp).await?;
    let mut stream = resp.bytes_stream();
    let mut done: u64 = 0;
    let mut last: i16 = -1;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        f.write_all(&chunk).await?;
        done += chunk.len() as u64;
        if let Some(t) = total {
            if t > 0 {
                let pct = ((done * 100) / t).min(100) as i16;
                if pct != last {
                    last = pct;
                    on(prog(step, format!("{label} {pct}%"), Some(pct as u8)));
                }
            }
        }
    }
    f.flush().await?;
    drop(f);
    tokio::fs::rename(&tmp, dest).await?;
    Ok(())
}

// ------------------------------------------------------------------ Ollama

async fn find_ollama(root: &Path) -> Option<PathBuf> {
    let mut candidates = vec![root.join("ollama").join("ollama.exe")];
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(l).join("Programs").join("Ollama").join("ollama.exe"));
    }
    for p in candidates {
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(out) = exec("where", &["ollama"]).await {
        if let Some(line) = out.lines().next() {
            let p = PathBuf::from(line.trim());
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

fn run_ollama_installer(installer: &Path, dir: &Path, models: &Path) -> Result<()> {
    let mut c = std::process::Command::new(installer);
    c.args(["/SP-", "/SILENT", "/NORESTART", "/SUPPRESSMSGBOXES"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.raw_arg(format!("/DIR=\"{}\"", dir.display()));
    }
    #[cfg(not(windows))]
    let _ = dir;
    c.env("OLLAMA_MODELS", models);
    let status = c.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(AgentError::Tool(format!(
            "the Ollama installer stopped with code {:?}",
            status.code()
        )))
    }
}

async fn api_up(base: &str) -> bool {
    client(5)
        .get(format!("{}/api/version", base.trim_end_matches('/')))
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

async fn ensure_server(base: &str, exe: &Path, models: &Path) -> Result<()> {
    if api_up(base).await {
        return Ok(());
    }
    let mut c = std::process::Command::new(exe);
    c.arg("serve").env("OLLAMA_MODELS", models);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.spawn()?;
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if api_up(base).await {
            return Ok(());
        }
    }
    Err(AgentError::Tool("Ollama did not start. Open the Ollama app once, then run setup again.".into()))
}

async fn pull_model(base: &str, model: &str, on: &mut (dyn FnMut(Progress) + Send)) -> Result<()> {
    let resp = client(180)
        .post(format!("{}/api/pull", base.trim_end_matches('/')))
        .json(&json!({"name": model, "stream": true}))
        .send()
        .await?;
    if !resp.status().is_success() {
        let t = resp.text().await.unwrap_or_default();
        return Err(AgentError::Tool(format!("could not download the model: {t}")));
    }
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        buf.extend_from_slice(&chunk?);
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
            if let Some(e) = v["error"].as_str() {
                return Err(AgentError::Tool(format!("model download failed: {e}")));
            }
            let status = v["status"].as_str().unwrap_or("");
            let pct = match (v["completed"].as_u64(), v["total"].as_u64()) {
                (Some(c), Some(t)) if t > 0 => Some(((c * 100) / t).min(100) as u8),
                _ => None,
            };
            let text = match pct {
                Some(p) => format!("Downloading {model}: {p}%"),
                None => format!("{model}: {status}"),
            };
            on(prog("model", text, pct));
        }
    }
    Ok(())
}

async fn setup_ollama(
    root: &Path,
    base: &str,
    model: &str,
    on: &mut (dyn FnMut(Progress) + Send),
) -> Result<()> {
    let models = root.join("models");
    tokio::fs::create_dir_all(&models).await?;
    let models_s = models.display().to_string();

    let exe = match find_ollama(root).await {
        Some(p) => {
            on(prog("ollama", "Ollama is already installed", Some(100)));
            p
        }
        None => {
            let dl = root.join("downloads");
            tokio::fs::create_dir_all(&dl).await?;
            let installer = dl.join("OllamaSetup.exe");
            download(OLLAMA_INSTALLER_URL, &installer, "ollama", "Downloading Ollama", on).await?;
            on(prog("ollama", "Installing Ollama (a few minutes)", None));
            let dir = root.join("ollama");
            let (i2, d2, m2) = (installer.clone(), dir.clone(), models.clone());
            tokio::task::spawn_blocking(move || run_ollama_installer(&i2, &d2, &m2))
                .await
                .map_err(|e| AgentError::Tool(e.to_string()))??;
            let _ = tokio::fs::remove_file(&installer).await;
            find_ollama(root)
                .await
                .ok_or_else(|| AgentError::Tool("Ollama installed but ollama.exe was not found".into()))?
        }
    };

    // Ollama reads OLLAMA_MODELS to decide where models are stored.
    let _ = exec("setx", &["OLLAMA_MODELS", &models_s]).await;

    on(prog("model", "Starting Ollama", None));
    ensure_server(base, &exe, &models).await?;
    pull_model(base, model, on).await?;
    Ok(())
}

// ----------------------------------------------------------------- whisper

fn find_file(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                if names.iter().any(|w| n.eq_ignore_ascii_case(w)) {
                    return Some(p);
                }
            }
        }
    }
    None
}

async fn setup_whisper(
    root: &Path,
    multilingual: bool,
    on: &mut (dyn FnMut(Progress) + Send),
) -> Result<(String, String)> {
    let dir = root.join("whisper");
    tokio::fs::create_dir_all(&dir).await?;

    let zip = dir.join("whisper-bin-x64.zip");
    download(WHISPER_ZIP_URL, &zip, "whisper", "Downloading offline speech program", on).await?;
    on(prog("whisper", "Unpacking", None));
    ps(
        "Expand-Archive -LiteralPath $env:JERN_ZIP -DestinationPath $env:JERN_DEST -Force; 'ok'",
        &[("JERN_ZIP", zip.display().to_string()), ("JERN_DEST", dir.display().to_string())],
    )
    .await?;
    let _ = tokio::fs::remove_file(&zip).await;

    let exe = find_file(&dir, &["whisper-cli.exe", "main.exe"])
        .ok_or_else(|| AgentError::Tool("whisper-cli.exe was not found in the download".into()))?;

    let (name, url) = if multilingual { MODEL_MULTI } else { MODEL_EN };
    let model = dir.join(name);
    if !model.exists() {
        download(url, &model, "speech-model", "Downloading speech model", on).await?;
    }
    Ok((exe.display().to_string(), model.display().to_string()))
}

// --------------------------------------------------------------- shortcuts

const LNK_MAKE: &str = r#"$d = if ($env:JERN_KIND -eq 'desktop') { [Environment]::GetFolderPath('Desktop') } else { [Environment]::GetFolderPath('Programs') }; $lnk = Join-Path $d 'Jern OS.lnk'; $s = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk); $s.TargetPath = $env:JERN_EXE; $s.WorkingDirectory = Split-Path $env:JERN_EXE; $s.IconLocation = $env:JERN_EXE; $s.Save(); 'ok'"#;
const LNK_REMOVE: &str = r#"$d = if ($env:JERN_KIND -eq 'desktop') { [Environment]::GetFolderPath('Desktop') } else { [Environment]::GetFolderPath('Programs') }; Remove-Item -LiteralPath (Join-Path $d 'Jern OS.lnk') -ErrorAction SilentlyContinue; 'ok'"#;
const RUN_ADD: &str = r#"Set-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Jern OS' -Value ([char]34 + $env:JERN_EXE + [char]34 + ' --hidden'); 'ok'"#;
const RUN_REMOVE: &str = r#"Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Jern OS' -ErrorAction SilentlyContinue; 'ok'"#;

async fn make_shortcut(kind: &str, exe: &Path) -> Result<()> {
    ps(LNK_MAKE, &[("JERN_KIND", kind.to_string()), ("JERN_EXE", exe.display().to_string())])
        .await
        .map(|_| ())
}

async fn remove_shortcut(kind: &str) -> Result<()> {
    ps(LNK_REMOVE, &[("JERN_KIND", kind.to_string())]).await.map(|_| ())
}

// ------------------------------------------------------------------- setup

pub async fn run_setup(
    opts: &SetupOptions,
    ollama_url: &str,
    exe: &Path,
    on: &mut (dyn FnMut(Progress) + Send),
) -> Result<SetupResult> {
    let root = PathBuf::from(opts.data_dir.trim());
    if root.as_os_str().is_empty() || root.parent().is_none() {
        return Err(AgentError::Tool(
            "Choose a folder, for example D:\\JernOS (not the drive itself).".into(),
        ));
    }
    on(prog("start", "Preparing folders", Some(0)));
    tokio::fs::create_dir_all(&root).await?;
    // marker file: uninstall only deletes folders that contain it
    tokio::fs::write(root.join(".jernos"), "Jern OS data folder. Safe to delete after uninstalling.").await?;

    let mut res = SetupResult::default();

    if opts.ollama {
        let model = opts.ollama_model.trim().to_string();
        match setup_ollama(&root, ollama_url, &model, on).await {
            Ok(()) => {
                res.ollama_model = model;
                if opts.embeddings {
                    // a very small model (about 45 MB) used only for memory search
                    match pull_model(ollama_url, "all-minilm", on).await {
                        Ok(()) => res.embed_model = "all-minilm".into(),
                        Err(e) => res.warnings.push(format!("Memory search model: {e}")),
                    }
                }
            }
            Err(e) => res.warnings.push(format!("Local AI: {e}")),
        }
    }

    if opts.whisper {
        match setup_whisper(&root, opts.whisper_multilingual, on).await {
            Ok((p, m)) => {
                res.whisper_path = p;
                res.whisper_model = m;
            }
            Err(e) => res.warnings.push(format!("Offline speech: {e}")),
        }
    }

    on(prog("shortcuts", "Setting up shortcuts", None));
    if opts.desktop_shortcut {
        if let Err(e) = make_shortcut("desktop", exe).await {
            res.warnings.push(format!("Desktop shortcut: {e}"));
        }
    }
    if opts.start_menu_shortcut {
        if let Err(e) = make_shortcut("start", exe).await {
            res.warnings.push(format!("Start menu shortcut: {e}"));
        }
    }
    if opts.autostart {
        if let Err(e) = ps(RUN_ADD, &[("JERN_EXE", exe.display().to_string())]).await {
            res.warnings.push(format!("Start with Windows: {e}"));
        }
    }

    on(prog("done", "Finished", Some(100)));
    Ok(res)
}

// --------------------------------------------------------------- uninstall

pub async fn run_uninstall(opts: &UninstallOptions, data_dir: &str) -> Result<Vec<String>> {
    let mut done = Vec::new();

    if opts.shortcuts {
        let _ = remove_shortcut("desktop").await;
        let _ = remove_shortcut("start").await;
        done.push("Removed the desktop and Start menu shortcuts".to_string());
    }
    if opts.autostart {
        let _ = ps(RUN_REMOVE, &[]).await;
        done.push("Removed start with Windows".to_string());
    }

    let root = PathBuf::from(data_dir.trim());
    let stop_ollama = || {
        for n in ["ollama app.exe", "ollama.exe", "ollama_llama_server.exe"] {
            let _ = kill_process(Some(n.to_string()), None);
        }
    };

    if opts.uninstall_ollama {
        let unins = root.join("ollama").join("unins000.exe");
        if unins.exists() {
            stop_ollama();
            let u = unins.clone();
            let ok = tokio::task::spawn_blocking(move || {
                std::process::Command::new(u).args(["/SILENT", "/NORESTART"]).status()
            })
            .await
            .map_err(|e| AgentError::Tool(e.to_string()))?
            .map(|s| s.success())
            .unwrap_or(false);
            done.push(if ok {
                "Uninstalled Ollama".to_string()
            } else {
                "Ollama's uninstaller did not finish; remove it in Windows Settings > Apps".to_string()
            });
        } else {
            done.push(
                "Ollama was not installed by Jern OS; remove it in Windows Settings > Apps if you want".to_string(),
            );
        }
    }

    if opts.delete_components {
        if root.as_os_str().is_empty() || root.parent().is_none() || !root.join(".jernos").exists() {
            return Err(AgentError::Tool(
                "That folder was not created by Jern OS setup, so it was not deleted.".into(),
            ));
        }
        stop_ollama();
        tokio::time::sleep(Duration::from_millis(800)).await;
        tokio::fs::remove_dir_all(&root).await?;
        let _ = exec("reg", &["delete", "HKCU\\Environment", "/v", "OLLAMA_MODELS", "/f"]).await;
        done.push(format!("Deleted {}", root.display()));
    }

    if done.is_empty() {
        done.push("Nothing was selected".to_string());
    }
    Ok(done)
}
