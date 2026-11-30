//! Extra tools that are not built in: plugins and MCP tool servers. They are offered to the model
//! as `plugin__<plugin>__<tool>` and `mcp__<server>__<tool>`. Every call asks for approval first
//! unless you set that tool to "Always allow" in Settings > Tool permissions.

use serde::Serialize;
use serde_json::Value;

use crate::{
    error::{AgentError, Result},
    mcp, plugins,
    settings::Settings,
};

#[derive(Debug, Clone, Serialize)]
pub struct ExtTool {
    pub name: String,
    pub description: String,
    pub args: String,
    pub source: String,
}

pub fn is_ext(name: &str) -> bool {
    name.starts_with("plugin__") || name.starts_with("mcp__")
}

/// Server names become part of a tool name, so they are made safe.
pub fn safe_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    t.replace("__", "_")
}

fn clip(s: &str, n: usize) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(n).collect()
}

pub fn tools(s: &Settings) -> Vec<ExtTool> {
    let mut out = Vec::new();
    for p in plugins::list_enabled(&s.plugins_disabled) {
        for t in &p.tools {
            out.push(ExtTool {
                name: format!("plugin__{}__{}", p.name, t.name),
                description: clip(&t.description, 120),
                args: plugins::compact_args(t),
                source: format!("plugin {}", p.name),
            });
        }
    }
    for m in s.mcp_servers.iter().filter(|m| m.enabled) {
        for t in mcp::cached(&m.name) {
            out.push(ExtTool {
                name: format!("mcp__{}__{}", safe_name(&m.name), t.name),
                description: clip(&t.description, 120),
                args: mcp::compact_args(&t.schema),
                source: format!("tool server {}", m.name),
            });
        }
    }
    out
}

/// Lines for the system prompt (kept short: at most 30 extra tools are listed).
pub fn prompt_block(s: &Settings) -> String {
    tools(s)
        .iter()
        .take(30)
        .map(|t| format!("- {} {} : {}", t.name, t.args, t.description))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a call will do, in words (shown in the approval sheet).
pub fn describe(name: &str, args: &Value) -> Option<String> {
    if let Some(rest) = name.strip_prefix("plugin__") {
        let (p, t) = rest.split_once("__")?;
        return plugins::describe(p, t, args);
    }
    if let Some(rest) = name.strip_prefix("mcp__") {
        let (srv, t) = rest.split_once("__")?;
        let shown: String = args.to_string().chars().take(200).collect();
        return Some(format!("Ask the tool server \"{srv}\" to run {t} with {shown}"));
    }
    None
}

pub async fn call(s: &Settings, name: &str, args: &Value) -> Result<String> {
    if let Some(rest) = name.strip_prefix("plugin__") {
        let (p, t) = rest.split_once("__").ok_or_else(|| AgentError::Tool("bad plugin tool name".into()))?;
        return plugins::call(&s.plugins_disabled, p, t, args).await;
    }
    if let Some(rest) = name.strip_prefix("mcp__") {
        let (srv, t) = rest.split_once("__").ok_or_else(|| AgentError::Tool("bad tool server name".into()))?;
        let server = s
            .mcp_servers
            .iter()
            .find(|m| m.enabled && safe_name(&m.name) == srv)
            .ok_or_else(|| AgentError::Tool("that tool server is not set up or is switched off".into()))?;
        return mcp::call(server, t, args).await;
    }
    Err(AgentError::Tool(format!("unknown tool '{name}'")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_server_names_safe() {
        assert_eq!(safe_name("my server!"), "my_server_");
        assert_eq!(safe_name("a__b"), "a_b");
        assert_eq!(safe_name("ok-name_1"), "ok-name_1");
    }

    #[test]
    fn recognizes_extension_tools() {
        assert!(is_ext("plugin__hello__greet"));
        assert!(is_ext("mcp__github__search"));
        assert!(!is_ext("list_dir"));
    }
}
