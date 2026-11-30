//! Git panel backend. Uses the git program that is already installed (no extra library,
//! so almost no extra memory). Everything runs inside the project folder.

use std::{path::Path, process::Stdio, time::Duration};

use serde_json::{json, Value};

use crate::{
    error::{AgentError, Result},
    memory::Memory,
    settings::Settings,
    tools::ws_path,
    workspace,
};

struct Out {
    code: i32,
    out: String,
    err: String,
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

async fn git(ws: &Path, args: &[&str], secs: u64) -> Result<Out> {
    let mut c = tokio::process::Command::new("git");
    c.args(["-c", "core.quotepath=false"])
        .args(args)
        .current_dir(ws)
        .env("GIT_TERMINAL_PROMPT", "0") // never wait for a password on a hidden terminal
        .env("LC_ALL", "C") // English messages, so we can recognize them
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let out = tokio::time::timeout(Duration::from_secs(secs), c.output())
        .await
        .map_err(|_| AgentError::Tool("git took too long and was stopped".into()))?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AgentError::Tool("Git is not installed or not on PATH. Install Git for Windows from git-scm.com.".into())
            } else {
                AgentError::Io(e)
            }
        })?;
    Ok(Out {
        code: out.status.code().unwrap_or(-1),
        out: String::from_utf8_lossy(&out.stdout).into_owned(),
        err: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

fn fail(o: &Out) -> AgentError {
    let m = if o.err.trim().is_empty() { o.out.trim() } else { o.err.trim() };
    AgentError::Tool(clip(m, 500))
}

/// Validate a path (must stay inside the project) and return it in git's form.
fn rel(s: &Settings, p: &str) -> Result<String> {
    ws_path(s, p)?;
    Ok(p.trim().trim_start_matches(|c| c == '/' || c == '\\').replace('\\', "/"))
}

fn paths(s: &Settings, args: &Value) -> Result<Vec<String>> {
    let list = args
        .get("paths")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AgentError::Tool("no files were given".into()))?;
    let mut out = Vec::new();
    for v in list {
        out.push(rel(s, v.as_str().unwrap_or(""))?);
    }
    if out.is_empty() {
        return Err(AgentError::Tool("no files were given".into()));
    }
    Ok(out)
}

fn digits_after(h: &str, key: &str) -> u64 {
    h.find(key)
        .map(|i| h[i + key.len()..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
        .and_then(|d| d.parse().ok())
        .unwrap_or(0)
}

async fn status(ws: &Path) -> Result<Value> {
    let o = git(ws, &["status", "--porcelain=v1", "-b"], 20).await?;
    if o.code != 0 {
        if o.err.contains("not a git repository") {
            return Ok(json!({ "is_repo": false }));
        }
        return Err(fail(&o));
    }
    let mut branch = String::new();
    let (mut ahead, mut behind) = (0u64, 0u64);
    let mut files = Vec::new();
    for line in o.out.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            let head = h.split("...").next().unwrap_or(h);
            let head = head.split(" [").next().unwrap_or(head);
            branch = head.strip_prefix("No commits yet on ").unwrap_or(head).to_string();
            ahead = digits_after(h, "ahead ");
            behind = digits_after(h, "behind ");
            continue;
        }
        if line.len() < 4 || !line.is_char_boundary(3) {
            continue;
        }
        let (xy, rest) = line.split_at(3);
        let mut ch = xy.chars();
        let (x, y) = (ch.next().unwrap_or(' '), ch.next().unwrap_or(' '));
        let path = rest.rsplit(" -> ").next().unwrap_or(rest).trim_matches('"');
        files.push(json!({ "path": path, "index": x.to_string(), "worktree": y.to_string() }));
    }
    let merging = ws.join(".git").join("MERGE_HEAD").exists();
    Ok(json!({ "is_repo": true, "branch": branch, "ahead": ahead, "behind": behind, "merging": merging, "files": files }))
}

/// Unified diff of one file (or of everything staged when no path is given).
async fn diff(s: &Settings, ws: &Path, args: &Value) -> Result<Value> {
    let staged = args.get("staged").and_then(|v| v.as_bool()).unwrap_or(false);
    let untracked = args.get("untracked").and_then(|v| v.as_bool()).unwrap_or(false);
    let path = args.get("path").and_then(|v| v.as_str()).map(|p| p.to_string());

    if untracked {
        // a new file: show it as one block of added lines
        let p = rel(s, path.as_deref().unwrap_or(""))?;
        let full = ws_path(s, &p)?;
        let meta = tokio::fs::metadata(&full).await?;
        if meta.is_dir() {
            return Ok(json!({ "diff": "(a new folder: stage it to see the files inside)" }));
        }
        if meta.len() > 200_000 {
            return Ok(json!({ "diff": "(new file is too large to preview)" }));
        }
        let text = match tokio::fs::read_to_string(&full).await {
            Ok(t) => t,
            Err(_) => return Ok(json!({ "diff": "Binary files differ" })),
        };
        let n = text.lines().count();
        let mut d = format!("@@ -0,0 +1,{n} @@\n");
        for l in text.lines() {
            d.push('+');
            d.push_str(l);
            d.push('\n');
        }
        return Ok(json!({ "diff": d }));
    }

    let mut a: Vec<String> = vec!["diff".into(), "--no-color".into(), if path.is_some() { "-U3".into() } else { "-U1".into() }];
    if staged {
        a.push("--cached".into());
    }
    if let Some(p) = &path {
        a.push("--".into());
        a.push(rel(s, p)?);
    }
    let refs: Vec<&str> = a.iter().map(|x| x.as_str()).collect();
    let o = git(ws, &refs, 30).await?;
    if o.code != 0 {
        return Err(fail(&o));
    }
    Ok(json!({ "diff": clip(&o.out, 200_000) }))
}

/// True when a text still has a complete <<<<<<< ======= >>>>>>> block.
fn has_conflict_markers(text: &str) -> bool {
    let mut start = false;
    let mut mid = false;
    for l in text.lines() {
        if l.starts_with("<<<<<<<") {
            start = true;
        } else if start && l == "=======" {
            mid = true;
        } else if start && mid && l.starts_with(">>>>>>>") {
            return true;
        }
    }
    false
}

fn branch_name_ok(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with('-')
        && n.len() < 200
        && n.chars().all(|c| !c.is_whitespace() && !c.is_control() && !"~^:?*[\\".contains(c))
}

pub async fn dispatch(s: &Settings, mem: &Memory, op: &str, args: &Value) -> Result<Value> {
    let ws = ws_path(s, "")?;
    let ws = ws.as_path();

    match op {
        "status" => status(ws).await,
        "diff" => diff(s, ws, args).await,

        "stage" => {
            let list = paths(s, args)?;
            // "Mark resolved" must not stage a file that still has conflict markers
            if args.get("resolve").and_then(|v| v.as_bool()).unwrap_or(false) {
                for p in &list {
                    let full = ws_path(s, p)?;
                    if let Ok(meta) = tokio::fs::metadata(&full).await {
                        if meta.is_file() && meta.len() < 1_000_000 {
                            if let Ok(text) = tokio::fs::read_to_string(&full).await {
                                if has_conflict_markers(&text) {
                                    return Err(AgentError::Tool(format!(
                                        "{p} still has conflict markers (<<<<<<<). Resolve them first, then save."
                                    )));
                                }
                            }
                        }
                    }
                }
            }
            let mut a = vec!["add".to_string(), "--".to_string()];
            a.extend(list);
            let refs: Vec<&str> = a.iter().map(|x| x.as_str()).collect();
            let o = git(ws, &refs, 30).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true }))
        }
        "unstage" => {
            let mut a = vec!["reset".to_string(), "-q".to_string(), "--".to_string()];
            a.extend(paths(s, args)?);
            let refs: Vec<&str> = a.iter().map(|x| x.as_str()).collect();
            let o = git(ws, &refs, 30).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true }))
        }
        "stage_all" => {
            let o = git(ws, &["add", "-A"], 60).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true }))
        }
        "unstage_all" => {
            let o = git(ws, &["reset", "-q"], 30).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true }))
        }

        // throw away changes in one file (new files go to the Recycle Bin)
        "discard" => {
            let p = rel(s, args.get("path").and_then(|v| v.as_str()).unwrap_or(""))?;
            if args.get("untracked").and_then(|v| v.as_bool()).unwrap_or(false) {
                workspace::trash(s, mem, &p).await?;
            } else {
                let o = git(ws, &["checkout", "--", p.as_str()], 30).await?;
                if o.code != 0 { return Err(fail(&o)); }
            }
            Ok(json!({ "ok": true }))
        }

        "commit" => {
            let msg = args.get("message").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if msg.is_empty() {
                return Err(AgentError::Tool("write a commit message first".into()));
            }
            let o = git(ws, &["commit", "-m", msg.as_str()], 60).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true, "output": clip(o.out.trim(), 400) }))
        }

        "log" => {
            let o = git(ws, &["log", "-n", "12", "--pretty=format:%h%x1f%an%x1f%ar%x1f%s"], 20).await?;
            if o.code != 0 {
                return Ok(json!({ "commits": [] })); // no commits yet
            }
            let commits: Vec<Value> = o
                .out
                .lines()
                .filter_map(|l| {
                    let p: Vec<&str> = l.split('\u{1f}').collect();
                    (p.len() == 4).then(|| json!({ "hash": p[0], "author": p[1], "when": p[2], "subject": p[3] }))
                })
                .collect();
            Ok(json!({ "commits": commits }))
        }

        "branches" => {
            let o = git(ws, &["branch", "--format=%(refname:short)"], 20).await?;
            if o.code != 0 { return Err(fail(&o)); }
            let list: Vec<&str> = o.out.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
            Ok(json!({ "branches": list }))
        }
        "checkout" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if !branch_name_ok(&name) {
                return Err(AgentError::Tool("that is not a valid branch name".into()));
            }
            let create = args.get("create").and_then(|v| v.as_bool()).unwrap_or(false);
            let a: Vec<&str> = if create { vec!["checkout", "-b", name.as_str()] } else { vec!["checkout", name.as_str()] };
            let o = git(ws, &a, 60).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true }))
        }

        // merge another branch into the current one; conflicts are reported, not treated as errors
        "merge" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if !branch_name_ok(&name) {
                return Err(AgentError::Tool("that is not a valid branch name".into()));
            }
            let o = git(ws, &["merge", "--no-edit", name.as_str()], 90).await?;
            if o.code != 0 {
                let all = format!("{}{}", o.out, o.err);
                if all.contains("CONFLICT") || all.contains("Automatic merge failed") {
                    return Ok(json!({ "ok": true, "conflicts": true, "output": clip(all.trim(), 400) }));
                }
                return Err(fail(&o));
            }
            Ok(json!({ "ok": true, "conflicts": false, "output": clip(o.out.trim(), 300) }))
        }
        "merge_abort" => {
            let o = git(ws, &["merge", "--abort"], 30).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true }))
        }
        "merge_continue" => {
            let o = git(ws, &["commit", "--no-edit"], 60).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true, "output": "Merge committed" }))
        }

        "push" => {
            let mut o = git(ws, &["push"], 90).await?;
            if o.code != 0 && o.err.contains("--set-upstream") {
                o = git(ws, &["push", "--set-upstream", "origin", "HEAD"], 90).await?;
            }
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true, "output": "Pushed" }))
        }
        "pull" => {
            let o = git(ws, &["pull", "--ff-only"], 90).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true, "output": clip(o.out.trim(), 300) }))
        }
        "init" => {
            let o = git(ws, &["init"], 20).await?;
            if o.code != 0 { return Err(fail(&o)); }
            Ok(json!({ "ok": true }))
        }

        other => Err(AgentError::Tool(format!("unknown git action '{other}'"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_conflict_markers() {
        let bad = "a\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> feature\nb\n";
        assert!(has_conflict_markers(bad));
        assert!(!has_conflict_markers("text\n=======\nmore\n"));
        assert!(!has_conflict_markers("<<<<<<< HEAD\nonly the start\n"));
    }

    #[test]
    fn checks_branch_names() {
        assert!(branch_name_ok("feature/login-page"));
        assert!(!branch_name_ok("-delete"));
        assert!(!branch_name_ok("has space"));
        assert!(!branch_name_ok("a:b"));
        assert!(!branch_name_ok(""));
    }

    #[test]
    fn reads_ahead_and_behind() {
        let h = "main...origin/main [ahead 2, behind 11]";
        assert_eq!(digits_after(h, "ahead "), 2);
        assert_eq!(digits_after(h, "behind "), 11);
        assert_eq!(digits_after("main", "ahead "), 0);
    }
}
