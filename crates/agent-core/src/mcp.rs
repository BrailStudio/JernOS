//! MCP client (Model Context Protocol). An MCP server is a program or web service that offers
//! tools, such as "read a GitHub issue" or "fetch a web page".
//!
//! Two ways to reach a server:
//!  - on this PC: Jern OS starts the program only when needed, talks to it over standard input and
//!    output (one JSON message per line), and stops it after two idle minutes;
//!  - on the network: "Streamable HTTP", where each message is a POST to the server's address
//!    (answers come back as plain JSON or as an event stream). Sign-in works with a token in a
//!    header; the OAuth browser sign-in flow is not supported.

use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex as StdMutex, OnceLock},
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Mutex,
};

use crate::{
    error::{AgentError, Result},
    settings::McpServer,
};

const IDLE_SECS: u64 = 120;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

struct Http {
    client: reqwest::Client,
    url: String,
    headers: Vec<(String, String)>,
    session: Option<String>,
    proto: Option<String>,
}

enum Link {
    Stdio { child: Child, stdin: ChildStdin, out: BufReader<ChildStdout> },
    Http(Http),
}

struct Proc {
    link: Link,
    next_id: u64,
    last_used: Instant,
}

static CACHE: OnceLock<StdMutex<HashMap<String, Vec<McpTool>>>> = OnceLock::new();
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();
static PROCS: OnceLock<Mutex<HashMap<String, Arc<Mutex<Proc>>>>> = OnceLock::new();

fn cache() -> &'static StdMutex<HashMap<String, Vec<McpTool>>> {
    CACHE.get_or_init(|| StdMutex::new(HashMap::new()))
}

fn procs() -> &'static Mutex<HashMap<String, Arc<Mutex<Proc>>>> {
    PROCS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn tool(msg: &str) -> AgentError {
    AgentError::Tool(msg.to_string())
}

// ---------------------------------------------------------------- tool list cache
// The list of each server's tools is remembered on disk, so the assistant knows what exists
// without contacting every server on every message.

pub fn init(path: PathBuf) {
    let _ = CACHE_PATH.set(path.clone());
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(map) = serde_json::from_str::<HashMap<String, Vec<McpTool>>>(&text) {
            if let Ok(mut g) = cache().lock() {
                *g = map;
            }
        }
    }
}

fn save_cache() {
    if let (Some(path), Ok(g)) = (CACHE_PATH.get(), cache().lock()) {
        if let Ok(text) = serde_json::to_string(&*g) {
            let _ = std::fs::write(path, text);
        }
    }
}

pub fn cached(server: &str) -> Vec<McpTool> {
    cache().lock().map(|g| g.get(server).cloned().unwrap_or_default()).unwrap_or_default()
}

pub fn forget(server: &str) {
    if let Ok(mut g) = cache().lock() {
        g.remove(server);
    }
    save_cache();
}

/// `{"query":"string (required)","limit":"number"}`, short enough for a small model.
pub fn compact_args(schema: &Value) -> String {
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let mut parts = Vec::new();
    if let Some(props) = schema["properties"].as_object() {
        for (k, v) in props.iter().take(6) {
            let ty = v["type"].as_str().unwrap_or("any");
            let req = if required.contains(&k.as_str()) { " (required)" } else { "" };
            parts.push(format!("\"{k}\":\"{ty}{req}\""));
        }
    }
    format!("{{{}}}", parts.join(","))
}

// ------------------------------------------------------------ talking over HTTP

fn http_error(status: reqwest::StatusCode, body: &str) -> AgentError {
    let short: String = body.chars().take(200).collect();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return AgentError::Tool(format!(
            "the tool server refused access ({status}). Add a token header (for example Authorization: Bearer ...). Browser sign-in (OAuth) is not supported. {short}"
        ));
    }
    AgentError::Tool(format!("the tool server answered {status}: {short}"))
}

async fn http_send(h: &Http, msg: &Value, secs: u64) -> Result<reqwest::Response> {
    let mut req = h
        .client
        .post(&h.url)
        .timeout(Duration::from_secs(secs))
        .header("Accept", "application/json, text/event-stream")
        .json(msg);
    for (k, v) in &h.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    if let Some(s) = &h.session {
        req = req.header("Mcp-Session-Id", s.as_str());
    }
    if let Some(p) = &h.proto {
        req = req.header("MCP-Protocol-Version", p.as_str());
    }
    req.send()
        .await
        .map_err(|e| AgentError::Tool(format!("could not reach the tool server ({e})")))
}

/// Find our answer among the messages the server sent (one object, or a list).
fn pick(v: &Value, id: u64) -> Result<Option<Value>> {
    let items: Vec<&Value> = match v.as_array() {
        Some(a) => a.iter().collect(),
        None => vec![v],
    };
    for m in items {
        if m.get("method").is_none() && m["id"].as_u64() == Some(id) {
            if let Some(e) = m.get("error") {
                let t = e["message"].as_str().unwrap_or("unknown error");
                return Err(AgentError::Tool(format!("tool server error: {t}")));
            }
            return Ok(Some(m["result"].clone()));
        }
    }
    Ok(None)
}

/// The server answers with an event stream: read events until ours arrives.
async fn read_sse(resp: reqwest::Response, id: u64) -> Result<Value> {
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let mut data = String::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| AgentError::Tool(format!("the tool server connection broke ({e})")))?;
        buf.extend_from_slice(&chunk);
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let raw: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim_end_matches(|c| c == '\r' || c == '\n');
            if line.is_empty() {
                // end of one event
                if !data.is_empty() {
                    if let Ok(v) = serde_json::from_str::<Value>(&data) {
                        if let Some(r) = pick(&v, id)? {
                            return Ok(r);
                        }
                    }
                    data.clear();
                }
            } else if let Some(d) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(d.strip_prefix(' ').unwrap_or(d));
            }
        }
    }
    Err(tool("the tool server closed the stream without an answer"))
}

async fn http_rpc(h: &mut Http, id: u64, msg: &Value, secs: u64) -> Result<Value> {
    let resp = http_send(h, msg, secs).await?;
    if let Some(sid) = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        h.session = Some(sid.to_string());
    }
    let status = resp.status();
    if !status.is_success() {
        let t = resp.text().await.unwrap_or_default();
        return Err(http_error(status, &t));
    }
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if ct.contains("text/event-stream") {
        read_sse(resp, id).await
    } else {
        let body = resp.text().await.map_err(|e| AgentError::Tool(format!("could not read the answer ({e})")))?;
        let v: Value = serde_json::from_str(&body).map_err(|_| tool("the tool server sent an answer that is not JSON"))?;
        pick(&v, id)?.ok_or_else(|| tool("the tool server did not answer the request"))
    }
}

// --------------------------------------------------------------------- processes

fn build_command(srv: &McpServer) -> Command {
    let mut prog = srv.command.trim().to_string();
    if cfg!(windows) {
        // npm tools are .cmd files on Windows
        let lower = prog.to_lowercase();
        if ["npx", "npm", "pnpm", "yarn"].contains(&lower.as_str()) {
            prog.push_str(".cmd");
        }
    }
    let mut c = Command::new(prog);
    c.args(&srv.args);
    for e in &srv.env {
        if !e.key.trim().is_empty() {
            c.env(e.key.trim(), &e.value);
        }
    }
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

async fn rpc(p: &mut Proc, method: &str, params: Value, secs: u64) -> Result<Value> {
    p.next_id += 1;
    let id = p.next_id;
    let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });

    match &mut p.link {
        Link::Http(h) => http_rpc(h, id, &msg, secs).await,
        Link::Stdio { stdin, out, .. } => {
            let line = msg.to_string() + "\n";
            stdin.write_all(line.as_bytes()).await?;
            stdin.flush().await?;
            tokio::time::timeout(Duration::from_secs(secs), async move {
                loop {
                    let mut buf = String::new();
                    let n = out.read_line(&mut buf).await?;
                    if n == 0 {
                        return Err(tool("the tool server stopped unexpectedly"));
                    }
                    let Ok(v) = serde_json::from_str::<Value>(buf.trim()) else { continue };
                    if let Some(r) = pick(&v, id)? {
                        return Ok(r);
                    }
                }
            })
            .await
            .map_err(|_| tool("the tool server did not answer in time"))?
        }
    }
}

/// A message that needs no answer.
async fn notify(p: &mut Proc, method: &str) -> Result<()> {
    let msg = json!({ "jsonrpc": "2.0", "method": method });
    match &mut p.link {
        Link::Stdio { stdin, .. } => {
            stdin.write_all((msg.to_string() + "\n").as_bytes()).await?;
            stdin.flush().await?;
        }
        Link::Http(h) => {
            // the server normally answers "202 Accepted"; a failure here is not fatal
            let _ = http_send(h, &msg, 15).await;
        }
    }
    Ok(())
}

async fn start(srv: &McpServer) -> Result<Proc> {
    let init = json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": { "name": "jern-os", "version": "0.1.0" }
    });

    if !srv.url.trim().is_empty() {
        // a server on the network
        let url = srv.url.trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(tool("the server address must start with http:// or https://"));
        }
        let headers: Vec<(String, String)> = srv
            .headers
            .iter()
            .filter(|h| !h.key.trim().is_empty())
            .map(|h| (h.key.trim().to_string(), h.value.clone()))
            .collect();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_default();
        let mut p = Proc {
            link: Link::Http(Http { client, url, headers, session: None, proto: None }),
            next_id: 0,
            last_used: Instant::now(),
        };
        let r = rpc(&mut p, "initialize", init, 30).await?;
        if let Link::Http(h) = &mut p.link {
            h.proto = r["protocolVersion"].as_str().map(|s| s.to_string());
        }
        notify(&mut p, "notifications/initialized").await?;
        return Ok(p);
    }

    // a program on this PC
    if srv.command.trim().is_empty() {
        return Err(tool("this tool server has no program and no address"));
    }
    let mut child = build_command(srv).spawn().map_err(|e| {
        AgentError::Tool(format!("could not start '{}' ({e}). Is it installed and on PATH?", srv.command))
    })?;
    let stdin = child.stdin.take().ok_or_else(|| tool("no input channel"))?;
    let stdout = child.stdout.take().ok_or_else(|| tool("no output channel"))?;
    let mut p = Proc {
        link: Link::Stdio { child, stdin, out: BufReader::new(stdout) },
        next_id: 0,
        last_used: Instant::now(),
    };
    rpc(&mut p, "initialize", init, 60).await?; // the first start of an npx server may need to download it
    notify(&mut p, "notifications/initialized").await?;
    Ok(p)
}

/// Stop a program, or end a network session.
async fn finish(p: &mut Proc) {
    match &mut p.link {
        Link::Stdio { child, .. } => {
            let _ = child.kill().await;
        }
        Link::Http(h) => {
            if let Some(s) = &h.session {
                let mut req = h.client.delete(&h.url).timeout(Duration::from_secs(3)).header("Mcp-Session-Id", s.as_str());
                for (k, v) in &h.headers {
                    req = req.header(k.as_str(), v.as_str());
                }
                let _ = req.send().await;
            }
        }
    }
}

fn is_alive(p: &mut Proc) -> bool {
    match &mut p.link {
        Link::Stdio { child, .. } => matches!(child.try_wait(), Ok(None)),
        Link::Http(_) => true,
    }
}

fn spawn_reaper(name: String) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let mut map = procs().lock().await;
            let Some(p) = map.get(&name).cloned() else { break };
            let idle = match p.try_lock() {
                Ok(g) => g.last_used.elapsed() > Duration::from_secs(IDLE_SECS),
                Err(_) => false, // busy
            };
            if idle {
                map.remove(&name);
                drop(map);
                let mut g = p.lock().await;
                finish(&mut g).await;
                break;
            }
        }
    });
}

async fn get(srv: &McpServer) -> Result<Arc<Mutex<Proc>>> {
    let mut map = procs().lock().await;
    if let Some(p) = map.get(&srv.name) {
        let alive = match p.try_lock() {
            Ok(mut g) => is_alive(&mut g),
            Err(_) => true, // in use right now
        };
        if alive {
            return Ok(p.clone());
        }
        map.remove(&srv.name);
    }
    let p = Arc::new(Mutex::new(start(srv).await?));
    map.insert(srv.name.clone(), p.clone());
    spawn_reaper(srv.name.clone());
    Ok(p)
}

/// Contact the server (starting it if needed), ask for its tools and remember them.
pub async fn refresh(srv: &McpServer) -> Result<Vec<McpTool>> {
    let p = get(srv).await?;
    let mut g = p.lock().await;
    g.last_used = Instant::now();

    let mut tools: Vec<McpTool> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..5 {
        let params = match &cursor {
            Some(c) => json!({ "cursor": c }),
            None => json!({}),
        };
        let r = rpc(&mut g, "tools/list", params, 30).await?;
        for t in r["tools"].as_array().cloned().unwrap_or_default() {
            tools.push(McpTool {
                name: t["name"].as_str().unwrap_or("").to_string(),
                description: t["description"].as_str().unwrap_or("").to_string(),
                schema: t["inputSchema"].clone(),
            });
        }
        cursor = r["nextCursor"].as_str().map(|s| s.to_string());
        if cursor.is_none() {
            break;
        }
    }
    tools.retain(|t| !t.name.is_empty());
    if let Ok(mut c) = cache().lock() {
        c.insert(srv.name.clone(), tools.clone());
    }
    save_cache();
    g.last_used = Instant::now();
    Ok(tools)
}

fn tool_text(r: &Value) -> Result<String> {
    let mut text = String::new();
    if let Some(items) = r["content"].as_array() {
        for it in items {
            match it["type"].as_str() {
                Some("text") => {
                    text.push_str(it["text"].as_str().unwrap_or(""));
                    text.push('\n');
                }
                Some(other) => text.push_str(&format!("[{other} content not shown]\n")),
                None => {}
            }
        }
    }
    if text.trim().is_empty() {
        text = if r.get("structuredContent").is_some() { r["structuredContent"].to_string() } else { "(no output)".into() };
    }
    let shown: String = text.chars().take(6000).collect();
    if r["isError"].as_bool() == Some(true) {
        Err(AgentError::Tool(shown))
    } else {
        Ok(shown)
    }
}

pub async fn call(srv: &McpServer, tool_name: &str, args: &Value) -> Result<String> {
    let args = if args.is_object() { args.clone() } else { json!({}) };
    let params = json!({ "name": tool_name, "arguments": args });

    let p = get(srv).await?;
    let first = {
        let mut g = p.lock().await;
        g.last_used = Instant::now();
        let r = rpc(&mut g, "tools/call", params.clone(), 90).await;
        g.last_used = Instant::now();
        r
    };

    // a network session may have expired: start a new one and try once more
    let r = match first {
        Err(AgentError::Tool(m)) if !srv.url.trim().is_empty() && m.contains("404") => {
            stop(&srv.name).await;
            let p = get(srv).await?;
            let mut g = p.lock().await;
            rpc(&mut g, "tools/call", params, 90).await?
        }
        other => other?,
    };
    tool_text(&r)
}

pub async fn stop(name: &str) {
    let p = procs().lock().await.remove(name);
    if let Some(p) = p {
        let mut g = p.lock().await;
        finish(&mut g).await;
    }
}

/// Called when Jern OS exits (programs only; network sessions simply expire).
pub fn shutdown_all() {
    if let Some(m) = PROCS.get() {
        if let Ok(map) = m.try_lock() {
            for p in map.values() {
                if let Ok(mut g) = p.try_lock() {
                    if let Link::Stdio { child, .. } = &mut g.link {
                        let _ = child.start_kill();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_our_answer() {
        let ok = json!({ "jsonrpc": "2.0", "id": 3, "result": { "x": 1 } });
        assert_eq!(pick(&ok, 3).unwrap(), Some(json!({ "x": 1 })));
        assert_eq!(pick(&ok, 4).unwrap(), None);
    }

    #[test]
    fn ignores_messages_from_the_server() {
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "id": 3 });
        assert_eq!(pick(&note, 3).unwrap(), None);
    }

    #[test]
    fn reports_errors_and_reads_lists() {
        let err = json!({ "jsonrpc": "2.0", "id": 1, "error": { "message": "nope" } });
        assert!(pick(&err, 1).is_err());
        let list = json!([{ "id": 9, "result": 1 }, { "id": 2, "result": { "ok": true } }]);
        assert_eq!(pick(&list, 2).unwrap(), Some(json!({ "ok": true })));
    }

    #[test]
    fn describes_arguments_briefly() {
        let schema = json!({
            "properties": { "q": { "type": "string" }, "n": { "type": "number" } },
            "required": ["q"]
        });
        let s = compact_args(&schema);
        assert!(s.contains("\"q\":\"string (required)\""));
        assert!(s.contains("\"n\":\"number\""));
        assert_eq!(compact_args(&json!({})), "{}");
    }
}
