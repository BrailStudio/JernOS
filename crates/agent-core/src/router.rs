use crate::{
    error::{AgentError, Result},
    governor::Governor,
    provider::{Anthropic, Ollama, OpenAiCompat, Provider},
    settings::{CloudProvider, Settings},
};

/// One model to try. The agent walks the list until one answers.
pub struct Candidate {
    pub local: bool,
    pub provider: Box<dyn Provider>,
}

pub fn local_provider(s: &Settings) -> Ollama {
    Ollama::new(&s.ollama_url, &s.ollama_model, &s.keep_alive, s.num_ctx)
}

fn is_local_url(u: &str) -> bool {
    u.contains("127.0.0.1") || u.contains("localhost")
}

/// A cloud provider is usable when it is enabled and has a URL, a model and a key
/// (a key is not needed for servers on this PC, like LM Studio).
fn usable(c: &CloudProvider) -> bool {
    c.enabled
        && !c.base_url.trim().is_empty()
        && !c.model.trim().is_empty()
        && (!c.api_key.trim().is_empty() || is_local_url(&c.base_url))
}

fn build_cloud(c: &CloudProvider) -> Box<dyn Provider> {
    match c.kind.as_str() {
        "anthropic" => Box::new(Anthropic::new(&c.name, &c.base_url, &c.api_key, &c.model)),
        _ => Box::new(OpenAiCompat::new(&c.name, &c.base_url, &c.api_key, &c.model)),
    }
}

fn cloud_candidates(s: &Settings) -> Vec<Candidate> {
    let mut list: Vec<&CloudProvider> = s.cloud.iter().filter(|c| usable(c)).collect();
    // stable sort: the preferred provider goes first, the rest keep their order
    list.sort_by_key(|c| if c.name == s.preferred { 0 } else { 1 });
    list.into_iter()
        .map(|c| Candidate { local: false, provider: build_cloud(c) })
        .collect()
}

/// Models that can look at a screenshot: cloud providers only.
pub fn vision_chain(s: &Settings) -> Result<Vec<Candidate>> {
    let clouds = cloud_candidates(s);
    if clouds.is_empty() {
        Err(AgentError::Provider(
            "Screen vision needs a cloud model that can read images. Add a provider in Settings.".into(),
        ))
    } else {
        Ok(clouds)
    }
}

/// Build the ordered list of models to try for this request.
/// auto  = local first when there is room and the prompt is short, otherwise cloud first;
///         whichever fails, the next one is tried.
pub fn chain(s: &Settings, input: &str, resident: bool, coding: bool) -> Result<Vec<Candidate>> {
    let local = || Candidate { local: true, provider: Box::new(local_provider(s)) };

    match s.provider.as_str() {
        "local" => Ok(vec![local()]),
        "cloud" => {
            let clouds = cloud_candidates(s);
            if clouds.is_empty() {
                Err(AgentError::Provider(
                    "Add a cloud provider with an API key in Settings, or switch to local.".into(),
                ))
            } else {
                Ok(clouds)
            }
        }
        _ => {
            let mut clouds = cloud_candidates(s);
            if clouds.is_empty() {
                return Ok(vec![local()]);
            }
            let roomy = resident || Governor::status().free_mb >= 1600;
            let mut out = Vec::new();
            if !coding && roomy && input.chars().count() <= 160 {
                out.push(local());
                out.append(&mut clouds);
            } else {
                out.append(&mut clouds);
                out.push(local());
            }
            Ok(out)
        }
    }
}
