use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AgentError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: String, // "user" | "assistant"
    pub content: String,
    /// Base64 JPEG screenshots attached to this message (only the newest one is kept).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(120))
        .build()
        .unwrap_or_default()
}

fn base(u: &str) -> String {
    u.trim().trim_end_matches('/').to_string()
}

fn api_error(who: &str, status: reqwest::StatusCode, body: &str) -> AgentError {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let msg = v["error"]["message"]
        .as_str()
        .or_else(|| v[0]["error"]["message"].as_str())
        .unwrap_or(body);
    let short: String = msg.chars().take(300).collect();
    AgentError::Provider(format!("{who} {status}: {short}"))
}

/// A language-model backend. Local (Ollama) and cloud providers all implement this.
#[async_trait]
pub trait Provider: Send + Sync {
    fn name(&self) -> String;

    /// Send the conversation, stream tokens through `on_token`, return the full reply.
    async fn chat(
        &self,
        system: &str,
        messages: &[Message],
        on_token: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String>;

    /// Free the model from RAM (no-op for cloud).
    async fn unload(&self) {}

    /// True when the model is already loaded in RAM.
    async fn is_resident(&self) -> bool {
        false
    }
}

// ---------------------------------------------------------------- Ollama

pub struct Ollama {
    url: String,
    model: String,
    keep_alive: String,
    num_ctx: u32,
    http: reqwest::Client,
}

impl Ollama {
    pub fn new(url: &str, model: &str, keep_alive: &str, num_ctx: u32) -> Self {
        Self {
            url: base(url),
            model: model.to_string(),
            keep_alive: keep_alive.to_string(),
            num_ctx,
            http: http(),
        }
    }
}

#[async_trait]
impl Provider for Ollama {
    fn name(&self) -> String {
        "local model".into()
    }

    async fn chat(
        &self,
        system: &str,
        messages: &[Message],
        on_token: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String> {
        let mut msgs = vec![json!({"role": "system", "content": system})];
        for m in messages {
            let mut v = json!({"role": m.role, "content": m.content});
            if !m.images.is_empty() {
                v["images"] = json!(m.images);
            }
            msgs.push(v);
        }
        let body = json!({
            "model": self.model,
            "messages": msgs,
            "stream": true,
            "keep_alive": self.keep_alive,
            "options": { "num_ctx": self.num_ctx, "temperature": 0.3 }
        });

        let resp = self
            .http
            .post(format!("{}/api/chat", self.url))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                AgentError::Provider(format!(
                    "could not reach Ollama at {} ({e}). Is Ollama running?",
                    self.url
                ))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(api_error("Ollama", status, &text));
        }

        let mut stream = resp.bytes_stream();
        let mut buf: Vec<u8> = Vec::new();
        let mut full = String::new();

        while let Some(chunk) = stream.next().await {
            buf.extend_from_slice(&chunk?);
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line);
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    if let Some(t) = v["message"]["content"].as_str() {
                        if !t.is_empty() {
                            full.push_str(t);
                            on_token(t);
                        }
                    }
                }
            }
        }
        Ok(full)
    }

    async fn unload(&self) {
        let _ = self
            .http
            .post(format!("{}/api/generate", self.url))
            .json(&json!({"model": self.model, "keep_alive": 0}))
            .send()
            .await;
    }

    async fn is_resident(&self) -> bool {
        let resp = self
            .http
            .get(format!("{}/api/ps", self.url))
            .timeout(Duration::from_secs(2))
            .send()
            .await;
        let Ok(resp) = resp else { return false };
        let Ok(v) = resp.json::<Value>().await else { return false };
        let latest = format!("{}:latest", self.model);
        v["models"]
            .as_array()
            .map(|a| {
                a.iter().any(|m| {
                    let n = m["name"].as_str().unwrap_or("");
                    n == self.model || n == latest
                })
            })
            .unwrap_or(false)
    }
}

// ------------------------------------------- OpenAI-compatible (most providers)

pub struct OpenAiCompat {
    label: String,
    base: String,
    key: String,
    model: String,
    http: reqwest::Client,
}

impl OpenAiCompat {
    pub fn new(label: &str, base_url: &str, key: &str, model: &str) -> Self {
        Self {
            label: label.to_string(),
            base: base(base_url),
            key: key.trim().to_string(),
            model: model.trim().to_string(),
            http: http(),
        }
    }
}

#[async_trait]
impl Provider for OpenAiCompat {
    fn name(&self) -> String {
        self.label.clone()
    }

    async fn chat(
        &self,
        system: &str,
        messages: &[Message],
        on_token: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String> {
        let mut msgs = vec![json!({"role": "system", "content": system})];
        for m in messages {
            let content = if m.images.is_empty() {
                json!(m.content)
            } else {
                let mut parts = vec![json!({"type": "text", "text": m.content})];
                for img in &m.images {
                    parts.push(json!({
                        "type": "image_url",
                        "image_url": { "url": format!("data:image/jpeg;base64,{img}") }
                    }));
                }
                json!(parts)
            };
            msgs.push(json!({"role": m.role, "content": content}));
        }
        let body = json!({
            "model": self.model,
            "messages": msgs,
            "stream": true,
            "temperature": 0.3
        });

        let mut req = self.http.post(format!("{}/chat/completions", self.base)).json(&body);
        if !self.key.is_empty() {
            req = req.bearer_auth(&self.key);
        }
        let resp = req.send().await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(api_error(&self.label, status, &text));
        }

        let mut stream = resp.bytes_stream();
        let mut buf: Vec<u8> = Vec::new();
        let mut full = String::new();

        'outer: while let Some(chunk) = stream.next().await {
            buf.extend_from_slice(&chunk?);
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line);
                let line = line.trim();
                let Some(data) = line.strip_prefix("data:") else { continue };
                let data = data.trim();
                if data == "[DONE]" {
                    break 'outer;
                }
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    if let Some(t) = v["choices"][0]["delta"]["content"].as_str() {
                        if !t.is_empty() {
                            full.push_str(t);
                            on_token(t);
                        }
                    }
                }
            }
        }
        Ok(full)
    }
}

// ------------------------------------------------------------- Anthropic

pub struct Anthropic {
    label: String,
    base: String,
    key: String,
    model: String,
    http: reqwest::Client,
}

impl Anthropic {
    pub fn new(label: &str, base_url: &str, key: &str, model: &str) -> Self {
        let b = if base_url.trim().is_empty() { "https://api.anthropic.com" } else { base_url };
        Self {
            label: label.to_string(),
            base: base(b),
            key: key.trim().to_string(),
            model: model.trim().to_string(),
            http: http(),
        }
    }
}

#[async_trait]
impl Provider for Anthropic {
    fn name(&self) -> String {
        self.label.clone()
    }

    async fn chat(
        &self,
        system: &str,
        messages: &[Message],
        on_token: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String> {
        let msgs: Vec<Value> = messages
            .iter()
            .map(|m| {
                let content = if m.images.is_empty() {
                    json!(m.content)
                } else {
                    let mut parts: Vec<Value> = m
                        .images
                        .iter()
                        .map(|img| {
                            json!({
                                "type": "image",
                                "source": { "type": "base64", "media_type": "image/jpeg", "data": img }
                            })
                        })
                        .collect();
                    parts.push(json!({"type": "text", "text": m.content}));
                    json!(parts)
                };
                json!({"role": m.role, "content": content})
            })
            .collect();
        let body = json!({
            "model": self.model,
            "max_tokens": 4096,
            "system": system,
            "messages": msgs
        });

        let resp = self
            .http
            .post(format!("{}/v1/messages", self.base))
            .header("x-api-key", &self.key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(api_error(&self.label, status, &text));
        }
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| AgentError::Provider(format!("{}: bad response ({e})", self.label)))?;

        let out = v["content"]
            .as_array()
            .map(|a| a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join(""))
            .unwrap_or_default();
        on_token(&out);
        Ok(out)
    }
}
