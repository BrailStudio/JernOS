use std::{
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::Value;

use crate::{
    error::{AgentError, Result},
    governor::{Governor, Heavy},
    settings::Settings,
};

/// Turn a 16 kHz mono WAV recording into text.
/// `wake` is true for short wake word checks: they only run offline (nothing is uploaded),
/// use fast settings, and are skipped when the assistant is busy.
pub async fn transcribe(s: &Settings, wav: Vec<u8>, gov: &Governor, wake: bool) -> Result<String> {
    if wav.len() < 2000 {
        return Err(AgentError::Tool("The recording was too short.".into()));
    }
    if wake && s.stt_mode != "local" {
        return Err(AgentError::Tool(
            "Wake word needs offline speech. Choose Offline (whisper.cpp) in Settings > Speech input.".into(),
        ));
    }
    match s.stt_mode.as_str() {
        "cloud" => cloud(s, wav).await,
        "local" => local(s, wav, gov, wake).await,
        _ => Err(AgentError::Tool(
            "Speech input is off. Choose a speech engine in Settings.".into(),
        )),
    }
}

/// Any OpenAI-compatible /audio/transcriptions endpoint (OpenAI, Groq, ...).
async fn cloud(s: &Settings, wav: Vec<u8>) -> Result<String> {
    let p = s
        .cloud
        .iter()
        .find(|c| c.name == s.stt_provider && c.kind != "anthropic")
        .ok_or_else(|| {
            AgentError::Tool(
                "Pick an OpenAI-compatible provider for speech in Settings (OpenAI or Groq work)."
                    .into(),
            )
        })?;

    let part = reqwest::multipart::Part::bytes(wav)
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| AgentError::Provider(e.to_string()))?;
    let mut form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("model", s.stt_model.clone())
        .text("response_format", "json");
    if !s.stt_language.is_empty() && s.stt_language != "auto" {
        form = form.text("language", s.stt_language.clone());
    }

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_default();
    let mut req = client
        .post(format!("{}/audio/transcriptions", p.base_url.trim().trim_end_matches('/')))
        .multipart(form);
    if !p.api_key.trim().is_empty() {
        req = req.bearer_auth(p.api_key.trim());
    }

    let resp = req.send().await?;
    let status = resp.status();
    let body = resp.text().await?;
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if !status.is_success() {
        let msg = v["error"]["message"].as_str().unwrap_or(&body);
        let short: String = msg.chars().take(300).collect();
        return Err(AgentError::Provider(format!("speech {status}: {short}")));
    }
    Ok(v["text"].as_str().unwrap_or("").trim().to_string())
}

/// Offline: run the whisper.cpp command-line program on a temp file.
async fn local(s: &Settings, wav: Vec<u8>, gov: &Governor, wake: bool) -> Result<String> {
    if s.whisper_path.trim().is_empty() || s.whisper_model.trim().is_empty() {
        return Err(AgentError::Tool(
            "Set the whisper.cpp program and model paths in Settings.".into(),
        ));
    }
    // one heavy job at a time (never together with the language model)
    let _slot = if wake {
        gov.try_acquire(Heavy::Speech)?
    } else {
        gov.acquire(Heavy::Speech, true).await?
    };

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("jernos-{stamp}.wav"));
    tokio::fs::write(&path, &wav).await?;

    let lang = if s.stt_language.is_empty() { "auto" } else { s.stt_language.as_str() };
    let mut cmd = tokio::process::Command::new(s.whisper_path.trim());
    cmd.arg("-m")
        .arg(s.whisper_model.trim())
        .arg("-f")
        .arg(&path)
        .args(["-nt", "-np", "-t", "2", "-l", lang]);
    if wake {
        // a short hint makes the recognizer spell the name right; greedy search is faster
        let hint = s.wake_words.split(',').next().unwrap_or("hey jern").trim().to_string();
        cmd.args(["--prompt", hint.as_str(), "-bs", "1", "-bo", "1", "-nf"]);
    }
    cmd.kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let out = tokio::time::timeout(Duration::from_secs(if wake { 20 } else { 90 }), cmd.output()).await;
    let _ = tokio::fs::remove_file(&path).await;
    let out = out.map_err(|_| AgentError::Tool("Speech recognition timed out.".into()))??;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let short: String = err.chars().take(300).collect();
        return Err(AgentError::Tool(format!("whisper failed: {short}")));
    }
    let text = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('['))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(text)
}
