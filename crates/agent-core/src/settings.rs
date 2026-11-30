use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One cloud (API) provider. `kind` is "openai" (any OpenAI-compatible API:
/// OpenAI, Gemini, Groq, OpenRouter, DeepSeek, Mistral, LM Studio, ...) or "anthropic".
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudProvider {
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub enabled: bool,
}

impl Default for CloudProvider {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: "openai".into(),
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
            enabled: true,
        }
    }
}

/// One environment variable for a tool server (often a secret token; stored in the OS secret store).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
}

/// A tool server that speaks MCP (Model Context Protocol) over standard input and output.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServer {
    pub name: String,
    /// Program to start (for a server on this PC). Leave empty when using an address.
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<EnvVar>,
    /// Address of a server on the network (MCP "Streamable HTTP"), for example https://example.com/mcp
    pub url: String,
    /// Extra request headers, for example Authorization: Bearer <token>. Values are secrets.
    pub headers: Vec<EnvVar>,
    pub enabled: bool,
}

impl Default for McpServer {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: String::new(),
            args: Vec::new(),
            env: Vec::new(),
            url: String::new(),
            headers: Vec::new(),
            enabled: true,
        }
    }
}

/// Saved as settings.json in the app data folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "auto" | "local" | "cloud"
    pub provider: String,
    pub ollama_url: String,
    pub ollama_model: String,
    /// How long Ollama keeps the model in RAM after the last request, e.g. "60s".
    pub keep_alive: String,
    /// Context window for the local model. Smaller = less RAM.
    pub num_ctx: u32,

    /// Cloud providers, tried in order (the preferred one first).
    pub cloud: Vec<CloudProvider>,
    pub preferred: String,

    /// Speech input: "off" | "cloud" | "local"
    pub stt_mode: String,
    /// Name of the cloud provider used for cloud speech-to-text.
    pub stt_provider: String,
    pub stt_model: String,
    pub stt_language: String,
    /// Path to whisper.cpp's whisper-cli(.exe) and to a ggml model file (offline mode).
    pub whisper_path: String,
    pub whisper_model: String,
    /// Tool servers (MCP) whose tools the assistant can use.
    pub mcp_servers: Vec<McpServer>,
    /// Folder with plugins (empty = the default folder inside the app data folder).
    pub plugins_dir: String,
    pub plugins_disabled: Vec<String>,
    /// Names of secrets currently kept in the OS secret store (not secret themselves).
    pub key_names: Vec<String>,
    /// Meaning-based memory search: "off" (word search only), "local" (a small Ollama model) or "cloud".
    pub embed_mode: String,
    pub embed_model: String,
    /// Name of the cloud provider used when embed_mode is "cloud".
    pub embed_provider: String,
    /// Add notes that match what you just said to the assistant's context (needs embeddings).
    pub auto_recall: bool,
    /// How closely (0 to 1) a note must match to be added automatically.
    pub recall_threshold: f32,
    /// GitHub repository (owner/name) whose latest release is checked for a newer version.
    pub update_repo: String,
    /// Look for a newer version once a day when the app starts.
    pub update_check: bool,
    /// Full path to msedge.exe or chrome.exe for browser control (empty = find one automatically).
    pub browser_path: String,
    /// Wake word spellings the recognizer may produce, separated by commas. The first one is used as a hint.
    pub wake_words: String,

    /// Project folder for Code mode.
    pub workspace: String,
    /// Folder where the setup wizard keeps downloads (models, speech files).
    pub data_dir: String,
    /// True once the first-run wizard was finished or skipped.
    pub setup_done: bool,

    /// tool name -> "allow" | "ask" | "deny" (overrides the built-in risk level)
    pub tool_policy: HashMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: "auto".into(),
            ollama_url: "http://127.0.0.1:11434".into(),
            ollama_model: "qwen2.5:1.5b".into(),
            keep_alive: "60s".into(),
            num_ctx: 3072,
            cloud: Vec::new(),
            preferred: String::new(),
            stt_mode: "off".into(),
            stt_provider: String::new(),
            stt_model: "whisper-1".into(),
            stt_language: "auto".into(),
            whisper_path: String::new(),
            whisper_model: String::new(),
            mcp_servers: Vec::new(),
            plugins_dir: String::new(),
            plugins_disabled: Vec::new(),
            key_names: Vec::new(),
            embed_mode: "off".into(),
            embed_model: "all-minilm".into(),
            embed_provider: String::new(),
            auto_recall: false,
            recall_threshold: 0.40,
            update_repo: String::new(),
            update_check: false,
            browser_path: String::new(),
            wake_words: "hey jern, jern, jurn, gern, yern, hey jurn".into(),
            workspace: String::new(),
            data_dir: String::new(),
            setup_done: false,
            tool_policy: HashMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.provider, "auto");
        assert_eq!(back.ollama_model, s.ollama_model);
    }

    #[test]
    fn an_older_settings_file_still_loads() {
        // fields added later fall back to their defaults
        let s: Settings = serde_json::from_str(r#"{ "provider": "local" }"#).unwrap();
        assert_eq!(s.provider, "local");
        assert_eq!(s.ollama_model, "qwen2.5:1.5b");
        assert!(s.cloud.is_empty());
        assert!(!s.auto_recall);
    }

    #[test]
    fn a_tool_server_defaults_to_enabled() {
        let m: McpServer = serde_json::from_str(r#"{ "name": "x", "command": "npx" }"#).unwrap();
        assert!(m.enabled);
        assert!(m.url.is_empty());
    }
}
