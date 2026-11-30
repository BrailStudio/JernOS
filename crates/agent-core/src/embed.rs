//! Memory that understands meaning. Notes are turned into small number lists ("embeddings") by a
//! tiny model, and a search finds the notes closest in meaning to what you ask, even when no word
//! matches ("my wifi code" finds "router password is on the fridge").
//!
//! It is optional and off by default. Vectors are stored in the same SQLite file and compared with
//! plain arithmetic, so there is no extra program or large library: a few thousand notes cost a
//! few MB and a search takes milliseconds. The only extra cost is the embedding model itself.

use std::{cmp::Ordering, collections::HashMap, time::Duration};

use serde_json::{json, Value};

use crate::{
    error::{AgentError, Result},
    memory::Memory,
    settings::Settings,
};

pub fn enabled(s: &Settings) -> bool {
    matches!(s.embed_mode.as_str(), "local" | "cloud") && !s.embed_model.trim().is_empty()
}

/// Vectors are only compared with vectors from the same model.
pub fn key(s: &Settings) -> String {
    format!("{}:{}", s.embed_mode, s.embed_model.trim())
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        for x in &mut v {
            *x /= n;
        }
    }
    v
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_f64()).map(|f| f as f32).collect())
        .unwrap_or_default()
}

/// Turn texts into unit-length vectors.
pub async fn embed(s: &Settings, texts: &[String]) -> Result<Vec<Vec<f32>>> {
    if texts.is_empty() {
        return Ok(vec![]);
    }
    let inputs: Vec<String> = texts.iter().map(|t| t.chars().take(2000).collect()).collect();
    let model = s.embed_model.trim().to_string();
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_default();

    let vectors: Vec<Vec<f32>> = match s.embed_mode.as_str() {
        "local" => {
            let url = format!("{}/api/embed", s.ollama_url.trim().trim_end_matches('/'));
            let resp = client
                .post(url)
                .json(&json!({ "model": model, "input": inputs, "keep_alive": "30s" }))
                .send()
                .await
                .map_err(|e| {
                    AgentError::Provider(format!("could not reach Ollama for memory search ({e}). Is it running?"))
                })?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                let short: String = body.chars().take(200).collect();
                return Err(AgentError::Provider(format!(
                    "the embedding model failed ({status}): {short}. Try: ollama pull {model}"
                )));
            }
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            v["embeddings"].as_array().map(|a| a.iter().map(floats).collect()).unwrap_or_default()
        }
        "cloud" => {
            let p = s
                .cloud
                .iter()
                .find(|c| c.name == s.embed_provider && c.kind != "anthropic")
                .ok_or_else(|| {
                    AgentError::Tool("Pick an OpenAI-compatible provider for memory search in Settings > Memory.".into())
                })?;
            let mut req = client
                .post(format!("{}/embeddings", p.base_url.trim().trim_end_matches('/')))
                .json(&json!({ "model": model, "input": inputs }));
            if !p.api_key.trim().is_empty() {
                req = req.bearer_auth(p.api_key.trim());
            }
            let resp = req.send().await?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                let short: String = body.chars().take(200).collect();
                return Err(AgentError::Provider(format!("embedding request failed ({status}): {short}")));
            }
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            v["data"].as_array().map(|a| a.iter().map(|d| floats(&d["embedding"])).collect()).unwrap_or_default()
        }
        _ => {
            return Err(AgentError::Tool(
                "Meaning-based memory search is off. Turn it on in Settings > Memory.".into(),
            ))
        }
    };

    if vectors.len() != texts.len() || vectors.iter().any(|v| v.is_empty()) {
        return Err(AgentError::Provider("the embedding model returned an unexpected answer".into()));
    }
    Ok(vectors.into_iter().map(normalize).collect())
}

/// Save a note, and index it for meaning search when that is switched on.
pub async fn remember(s: &Settings, mem: &Memory, text: &str) -> Result<String> {
    let id = mem.add_note(text)?;
    if !enabled(s) {
        return Ok("saved".into());
    }
    match embed(s, &[text.to_string()]).await {
        Ok(mut v) => {
            mem.set_vector(id, &key(s), &v.remove(0))?;
            Ok("saved and indexed".into())
        }
        Err(e) => Ok(format!("saved (not indexed yet: {e})")),
    }
}

pub struct Hit {
    pub id: i64,
    pub text: String,
    /// Closeness in meaning, 0 to 1 (0 when it was found by words only).
    pub score: f32,
}

/// Find notes. Words and meaning are combined (reciprocal rank fusion).
/// With `vector_only` only notes that are close in meaning are returned, and a failure is an error
/// (used for automatic recall, which must never add noise).
pub async fn search(s: &Settings, mem: &Memory, query: &str, limit: usize, vector_only: bool) -> Result<Vec<Hit>> {
    let mut fused: HashMap<i64, f32> = HashMap::new();
    let mut cos: HashMap<i64, f32> = HashMap::new();

    if !vector_only {
        for (rank, (id, _)) in mem.search_fts(query, 10)?.into_iter().enumerate() {
            *fused.entry(id).or_insert(0.0) += 1.0 / (60.0 + rank as f32);
        }
    }

    if enabled(s) {
        match embed(s, &[query.to_string()]).await {
            Ok(mut q) => {
                let qv = q.remove(0);
                let mut scored: Vec<(i64, f32)> = mem
                    .all_vectors(&key(s))?
                    .into_iter()
                    .filter(|(_, v)| v.len() == qv.len())
                    .map(|(id, v)| (id, dot(&qv, &v)))
                    .collect();
                scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
                for (rank, (id, sc)) in scored.into_iter().take(10).enumerate() {
                    cos.insert(id, sc);
                    *fused.entry(id).or_insert(0.0) += 1.0 / (60.0 + rank as f32);
                }
            }
            Err(e) => {
                if vector_only {
                    return Err(e);
                } // otherwise fall back to word search
            }
        }
    } else if vector_only {
        return Ok(vec![]);
    }

    let mut ranked: Vec<(i64, f32)> = fused.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
    if vector_only {
        ranked.retain(|(id, _)| cos.get(id).copied().unwrap_or(0.0) >= s.recall_threshold);
    }
    let ids: Vec<i64> = ranked.iter().take(limit).map(|(id, _)| *id).collect();
    let texts: HashMap<i64, String> = mem.notes_by_ids(&ids)?.into_iter().collect();
    Ok(ids
        .into_iter()
        .filter_map(|id| {
            texts.get(&id).map(|t| Hit { id, text: t.clone(), score: cos.get(&id).copied().unwrap_or(0.0) })
        })
        .collect())
}

/// Give every note a vector (after switching embeddings on, or changing the model).
/// Returns (notes indexed now, notes still without a vector).
pub async fn reindex(s: &Settings, mem: &Memory) -> Result<(usize, usize)> {
    if !enabled(s) {
        return Err(AgentError::Tool("Turn on meaning-based search first.".into()));
    }
    let k = key(s);
    let mut done = 0usize;
    loop {
        let batch = mem.notes_without_vector(&k, 16)?;
        if batch.is_empty() || done >= 5000 {
            break;
        }
        let texts: Vec<String> = batch.iter().map(|(_, t)| t.clone()).collect();
        let vecs = embed(s, &texts).await?;
        for ((id, _), v) in batch.iter().zip(vecs) {
            mem.set_vector(*id, &k, &v)?;
            done += 1;
        }
    }
    Ok((done, mem.count_without_vector(&k)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_are_made_unit_length() {
        let n = normalize(vec![3.0, 4.0]);
        assert!((n[0] - 0.6).abs() < 1e-6);
        assert!((n[1] - 0.8).abs() < 1e-6);
        assert_eq!(normalize(vec![0.0, 0.0]), vec![0.0, 0.0]);
    }

    #[test]
    fn similar_directions_score_higher() {
        let a = normalize(vec![1.0, 0.0]);
        let near = normalize(vec![0.9, 0.1]);
        let far = normalize(vec![0.0, 1.0]);
        assert!(dot(&a, &near) > dot(&a, &far));
    }

    #[test]
    fn reads_numbers_from_json() {
        assert_eq!(floats(&serde_json::json!([1.0, 2.5])), vec![1.0_f32, 2.5_f32]);
        assert!(floats(&serde_json::json!("x")).is_empty());
    }
}
