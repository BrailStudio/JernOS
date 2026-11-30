//! File access for the Cowork editor. Everything stays inside the project folder.

use serde::Serialize;
use serde_json::json;

use crate::{
    error::{AgentError, Result},
    memory::Memory,
    settings::Settings,
    tools::{self, ws_path, SKIP_DIRS},
};

#[derive(Debug, Clone, Serialize)]
pub struct FsEntry {
    pub name: String,
    pub is_dir: bool,
}

/// One folder level (the explorer loads folders only when you open them).
pub async fn list(s: &Settings, rel: &str) -> Result<Vec<FsEntry>> {
    let dir = ws_path(s, rel)?;
    let mut rd = tokio::fs::read_dir(&dir).await?;
    let mut out = Vec::new();
    while let Some(e) = rd.next_entry().await? {
        let name = e.file_name().to_string_lossy().into_owned();
        let is_dir = e.file_type().await.map(|t| t.is_dir()).unwrap_or(false);
        if is_dir && SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        out.push(FsEntry { name, is_dir });
        if out.len() >= 1000 {
            break;
        }
    }
    out.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

pub async fn read(s: &Settings, rel: &str) -> Result<String> {
    let p = ws_path(s, rel)?;
    let meta = tokio::fs::metadata(&p).await?;
    if meta.is_dir() {
        return Err(AgentError::Tool("that is a folder".into()));
    }
    if meta.len() > 1_000_000 {
        return Err(AgentError::Tool(
            "This file is larger than 1 MB. Open it in VS Code instead (button at the top).".into(),
        ));
    }
    let bytes = tokio::fs::read(&p).await?;
    String::from_utf8(bytes)
        .map_err(|_| AgentError::Tool("This looks like a binary file, so it cannot be edited here.".into()))
}

pub async fn write(s: &Settings, rel: &str, content: &str) -> Result<()> {
    let p = ws_path(s, rel)?;
    if let Some(parent) = p.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&p, content.as_bytes()).await?;
    Ok(())
}

pub async fn create(s: &Settings, rel: &str, is_dir: bool) -> Result<()> {
    if rel.trim().is_empty() {
        return Err(AgentError::Tool("give the new item a name".into()));
    }
    let p = ws_path(s, rel)?;
    if p.exists() {
        return Err(AgentError::Tool("that name already exists".into()));
    }
    if is_dir {
        tokio::fs::create_dir_all(&p).await?;
    } else {
        if let Some(parent) = p.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&p, b"").await?;
    }
    Ok(())
}

/// Move to the Recycle Bin (never a permanent delete).
pub async fn trash(s: &Settings, mem: &Memory, rel: &str) -> Result<String> {
    if rel.trim().is_empty() {
        return Err(AgentError::Tool("the project folder itself cannot be deleted here".into()));
    }
    let p = ws_path(s, rel)?;
    tools::run("trash", &json!({ "path": p.display().to_string() }), mem, s).await
}

/// A command typed by the user in the Output panel.
pub async fn run(s: &Settings, mem: &Memory, cmd: &str) -> Result<String> {
    tools::run("code_run", &json!({ "command": cmd }), mem, s).await
}
