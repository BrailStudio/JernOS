//! Update check. Looks at the latest release of a GitHub repository (yours: the one the installer is
//! published to) and, if it is newer, downloads the installer and starts it.
//!
//! This is deliberately simple. There is no signature check of the download beyond the HTTPS
//! connection to github.com and the repository you configured, so only point it at a repository
//! you control.

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::{
    error::{AgentError, Result},
    setup::Progress,
};

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    /// The release page, to read what changed.
    pub page: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
}

fn name_ok(p: &str) -> bool {
    !p.is_empty() && p.len() <= 100 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
}

/// "owner/name"
pub fn valid_repo(r: &str) -> bool {
    let mut it = r.trim().split('/');
    match (it.next(), it.next(), it.next()) {
        (Some(a), Some(b), None) => name_ok(a) && name_ok(b),
        _ => false,
    }
}

fn parse_version(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(|c| c == 'v' || c == 'V')
        .split(|c| c == '.' || c == '-' || c == '+')
        .map_while(|p| p.parse::<u64>().ok())
        .collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let a = parse_version(latest);
    let b = parse_version(current);
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

pub async fn check(repo: &str, current: &str) -> Result<UpdateInfo> {
    let repo = repo.trim();
    if !valid_repo(repo) {
        return Err(AgentError::Tool("Enter the GitHub repository as owner/name.".into()));
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("jern-os-updater")
        .build()
        .unwrap_or_default();
    let resp = client
        .get(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(AgentError::Tool(
            "No release was found. Publish a release in that repository first (a private repository is not visible).".into(),
        ));
    }
    if !status.is_success() {
        return Err(AgentError::Tool(format!("GitHub answered {status}. Try again later.")));
    }
    let v: Value = resp.json().await?;

    let latest = v["tag_name"].as_str().unwrap_or("").trim_start_matches(|c| c == 'v' || c == 'V').to_string();
    if latest.is_empty() {
        return Err(AgentError::Tool("The latest release has no version tag.".into()));
    }

    // the Windows installer: prefer a *setup*.exe, otherwise the first .exe
    let assets: Vec<&Value> = v["assets"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let exe = |a: &&Value| a["name"].as_str().unwrap_or("").to_lowercase().ends_with(".exe");
    let pick = assets
        .iter()
        .find(|a| exe(a) && a["name"].as_str().unwrap_or("").to_lowercase().contains("setup"))
        .or_else(|| assets.iter().find(|a| exe(a)));

    Ok(UpdateInfo {
        current: current.to_string(),
        newer: is_newer(&latest, current),
        latest,
        page: v["html_url"].as_str().unwrap_or("").to_string(),
        notes: v["body"].as_str().unwrap_or("").chars().take(1500).collect(),
        asset_name: pick.and_then(|a| a["name"].as_str()).unwrap_or("").to_string(),
        asset_url: pick.and_then(|a| a["browser_download_url"].as_str()).unwrap_or("").to_string(),
    })
}

/// Download the installer from the release and start it. The caller then closes the app.
pub async fn install(repo: &str, asset_url: &str, on: &mut (dyn FnMut(Progress) + Send)) -> Result<()> {
    let repo = repo.trim();
    let prefix = format!("https://github.com/{repo}/releases/download/");
    if !valid_repo(repo) || !asset_url.starts_with(&prefix) || !asset_url.to_lowercase().ends_with(".exe") {
        return Err(AgentError::Tool(
            "That download does not belong to the repository you set, so it was not started.".into(),
        ));
    }
    let dir = std::env::temp_dir().join("jernos-update");
    tokio::fs::create_dir_all(&dir).await?;
    let dest = dir.join("jern-os-setup.exe");
    let _ = tokio::fs::remove_file(&dest).await;
    crate::setup::download(asset_url, &dest, "update", "Downloading the update", on).await?;
    std::process::Command::new(&dest).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v1.2.0", "1.1.9"));
        assert!(is_newer("0.10", "0.2"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.2", "0.10"));
        assert!(!is_newer("1.0", "1.0.0"));
    }

    #[test]
    fn checks_repository_names() {
        assert!(valid_repo("someone/jern-os"));
        assert!(!valid_repo("someone"));
        assert!(!valid_repo("a/b/c"));
        assert!(!valid_repo("bad repo/x"));
        assert!(!valid_repo("/x"));
    }
}
