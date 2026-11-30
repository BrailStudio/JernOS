//! API keys and tokens are kept in the operating system's secret store (Windows Credential
//! Manager), not in settings.json. The settings file only lists the names of what is stored.

use crate::settings::Settings;

const SERVICE: &str = "Jern OS";

fn entry(name: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(SERVICE, name).ok()
}

fn get(name: &str) -> Option<String> {
    entry(name)?.get_password().ok().filter(|s| !s.is_empty())
}

fn set(name: &str, value: &str) -> bool {
    entry(name).map(|e| e.set_password(value).is_ok()).unwrap_or(false)
}

fn delete(name: &str) {
    if let Some(e) = entry(name) {
        let _ = e.delete_credential();
    }
}

/// True when the secret store really works on this PC.
pub fn available() -> bool {
    let n = "self-test";
    let ok = set(n, "ok") && get(n).as_deref() == Some("ok");
    delete(n);
    ok
}

pub fn store_name() -> &'static str {
    if cfg!(windows) {
        "Windows Credential Manager"
    } else if cfg!(target_os = "macos") {
        "the macOS Keychain"
    } else {
        "the system secret service"
    }
}

fn cloud_name(provider: &str) -> String {
    format!("cloud:{provider}")
}

fn env_name(server: &str, key: &str) -> String {
    format!("mcp:{server}:{key}")
}

fn header_name(server: &str, key: &str) -> String {
    format!("mcp:{server}:header:{key}")
}

/// After loading settings.json: fill in secrets from the secret store.
/// Values still found in the file (older versions kept keys there) are left alone, and are
/// moved to the secret store the next time settings are saved.
pub fn fill(s: &mut Settings) {
    for p in s.cloud.iter_mut() {
        if p.api_key.is_empty() {
            if let Some(v) = get(&cloud_name(&p.name)) {
                p.api_key = v;
            }
        }
    }
    for m in s.mcp_servers.iter_mut() {
        for e in m.env.iter_mut() {
            if e.value.is_empty() && !e.key.trim().is_empty() {
                if let Some(v) = get(&env_name(&m.name, e.key.trim())) {
                    e.value = v;
                }
            }
        }
        for h in m.headers.iter_mut() {
            if h.value.is_empty() && !h.key.trim().is_empty() {
                if let Some(v) = get(&header_name(&m.name, h.key.trim())) {
                    h.value = v;
                }
            }
        }
    }
}

/// Store every secret in the secret store and return the copy to write to disk, with those secrets
/// removed. A secret that could not be stored safely stays in the file copy (better than losing it).
/// `old_names` are the secrets stored last time; any that are no longer used are deleted.
pub fn store_and_strip(s: &Settings, old_names: &[String]) -> Settings {
    let mut out = s.clone();
    let mut kept: Vec<String> = Vec::new();

    for p in out.cloud.iter_mut() {
        let n = cloud_name(&p.name);
        if p.api_key.trim().is_empty() {
            delete(&n);
        } else if set(&n, &p.api_key) {
            kept.push(n);
            p.api_key.clear();
        }
    }
    for m in out.mcp_servers.iter_mut() {
        let server = m.name.clone();
        for e in m.env.iter_mut() {
            if e.key.trim().is_empty() {
                continue;
            }
            let n = env_name(&server, e.key.trim());
            if e.value.is_empty() {
                delete(&n);
            } else if set(&n, &e.value) {
                kept.push(n);
                e.value.clear();
            }
        }
    }
    for m in out.mcp_servers.iter_mut() {
        let server = m.name.clone();
        for h in m.headers.iter_mut() {
            if h.key.trim().is_empty() {
                continue;
            }
            let n = header_name(&server, h.key.trim());
            if h.value.is_empty() {
                delete(&n);
            } else if set(&n, &h.value) {
                kept.push(n);
                h.value.clear();
            }
        }
    }
    for old in old_names {
        if !kept.contains(old) {
            delete(old);
        }
    }
    out.key_names = kept;
    out
}
