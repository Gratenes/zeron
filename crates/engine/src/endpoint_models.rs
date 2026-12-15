use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use zeron_proto::{HarnessId, Model, ModelProvider, ReasoningLevel};

const FRESH: Duration = Duration::from_secs(600);
const RETRY: Duration = Duration::from_secs(60);
const FIRST_WAIT: Duration = Duration::from_secs(4);
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PAGES: usize = 10;
const EXTRA_MODELS_FILE: &str = "extra-models.json";

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
    base_url: String,
    key: String,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    fn cache_key(&self) -> String {
        let digest = Sha256::digest(format!("{}\n{}", self.base_url, self.key).as_bytes());
        crate::repos::hex(&digest)
    }

    fn host(&self) -> String {
        reqwest::Url::parse(&self.base_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    id: String,
    label: String,
    owner: Option<String>,
}

struct Entry {
    models: Option<Vec<Listed>>,
    checked: Instant,
    refreshing: bool,
}

fn cache() -> &'static Mutex<HashMap<String, Entry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn is_anthropic(base_url: &str) -> bool {
    reqwest::Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(|host| host == "api.anthropic.com"))
        .unwrap_or(true)
}

pub(crate) fn active_claude_endpoint(data_dir: &Path) -> Option<Endpoint> {
    let accounts = data_dir.join("agent-accounts");
    let id = std::fs::read_to_string(accounts.join("active-claude-key")).ok()?;
    let id = id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let slot: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(accounts.join("claude-code").join(format!("{id}.json"))).ok()?,
    )
    .ok()?;
    let credentials = slot.get("credentials")?;
    let key = credentials.get("key")?.as_str()?.trim();
    let base_url = credentials.get("baseUrl")?.as_str()?.trim().trim_end_matches('/');
    if key.is_empty() || base_url.is_empty() || is_anthropic(base_url) {
        return None;
    }
    Some(Endpoint {
        base_url: base_url.to_owned(),
        key: key.to_owned(),
    })
}

fn parse_page(body: &serde_json::Value) -> (Vec<Listed>, Option<String>) {
    let listed = body
        .get("data")
        .and_then(|data| data.as_array())
        .map(|data| {
            data.iter()
                .filter_map(|entry| {
                    let id = entry.get("id")?.as_str()?.trim();
                    if id.is_empty() {
                        return None;
                    }
                    let label = entry
                        .get("display_name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id);
                    let owner = entry
                        .get("owned_by")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    Some(Listed {
                        id: id.to_owned(),
                        label: label.to_owned(),
                        owner,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let next = body
        .get("has_more")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        .then(|| body.get("last_id").and_then(|v| v.as_str()).map(str::to_owned))
        .flatten();
    (listed, next)
}

async fn fetch(endpoint: &Endpoint) -> Result<Vec<Listed>, String> {
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .user_agent(concat!("zeron/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| error.without_url().to_string())?;
    let url = format!("{}/v1/models", endpoint.base_url);
    let mut listed = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = vec![("limit", "1000".to_owned())];
        if let Some(after) = &after {
            query.push(("after_id", after.clone()));
        }
        let response = client
            .get(&url)
            .query(&query)
            .header("x-api-key", &endpoint.key)
            .bearer_auth(&endpoint.key)
            .header("anthropic-version", "2023-06-01")
            .send()
            .await
            .map_err(|error| error.without_url().to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|error| error.without_url().to_string())?;
        let (page, next) = parse_page(&body);
        listed.extend(page);
        match next {
            Some(next) if after.as_deref() != Some(next.as_str()) => after = Some(next),
            _ => break,
        }
    }
    Ok(listed)
}

async fn refresh(cache_key: String, endpoint: Endpoint) -> Vec<Listed> {
    let result = fetch(&endpoint).await;
    if let Err(error) = &result {
        tracing::warn!(host = %endpoint.host(), %error, "Endpoint model list unavailable");
    }
    let mut map = cache().lock().unwrap_or_else(|e| e.into_inner());
    let entry = map.entry(cache_key).or_insert(Entry {
        models: None,
        checked: Instant::now(),
        refreshing: false,
    });
    entry.checked = Instant::now();
    entry.refreshing = false;
    if let Ok(listed) = result {
        tracing::info!(host = %endpoint.host(), model_count = listed.len(), "Endpoint model list");
        entry.models = Some(listed);
    }
    entry.models.clone().unwrap_or_default()
}

pub(crate) async fn endpoint_models(endpoint: &Endpoint) -> Vec<Listed> {
    let cache_key = endpoint.cache_key();
    let (cached, start) = {
        let mut map = cache().lock().unwrap_or_else(|e| e.into_inner());
        match map.get_mut(&cache_key) {
            Some(entry) => {
                let ttl = if entry.models.is_some() { FRESH } else { RETRY };
                let start = !entry.refreshing && entry.checked.elapsed() >= ttl;
                if start {
                    entry.refreshing = true;
                }
                (Some(entry.models.clone().unwrap_or_default()), start)
            }
            None => {
                map.insert(
                    cache_key.clone(),
                    Entry {
                        models: None,
                        checked: Instant::now(),
                        refreshing: true,
                    },
                );
                (None, true)
            }
        }
    };
    let task = start.then(|| tokio::spawn(refresh(cache_key, endpoint.clone())));
    match (cached, task) {
        (Some(cached), _) => cached,
        (None, Some(task)) => tokio::time::timeout(FIRST_WAIT, task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default(),
        (None, None) => Vec::new(),
    }
}

pub(crate) fn extra_models(data_dir: &Path, harness: HarnessId) -> Vec<Listed> {
    let Ok(text) = std::fs::read_to_string(data_dir.join(EXTRA_MODELS_FILE)) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_str::<serde_json::Value>(&text) else {
        tracing::warn!(file = EXTRA_MODELS_FILE, "Extra models file unreadable");
        return Vec::new();
    };
    let Some(slug) = serde_json::to_value(harness).ok().and_then(|v| v.as_str().map(str::to_owned)) else {
        return Vec::new();
    };
    file.get(&slug)
        .and_then(|list| list.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|entry| {
                    let (id, label) = match entry {
                        serde_json::Value::String(id) => (id.trim(), None),
                        serde_json::Value::Object(fields) => (
                            fields.get("id")?.as_str()?.trim(),
                            fields.get("label").and_then(|v| v.as_str()).map(str::trim),
                        ),
                        _ => return None,
                    };
                    (!id.is_empty()).then(|| Listed {
                        id: id.to_owned(),
                        label: label.filter(|s| !s.is_empty()).unwrap_or(id).to_owned(),
                        owner: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn provider_name(id: &str) -> String {
    match id {
        "openai" => "OpenAI".to_owned(),
        "copilot" => "Copilot".to_owned(),
        "ollama" => "Ollama".to_owned(),
        "deepseek" => "DeepSeek".to_owned(),
        "google" => "Google".to_owned(),
        "xai" => "xAI".to_owned(),
        _ => {
            let mut chars = id.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}

pub(crate) fn merge(mut models: Vec<Model>, listed: Vec<Listed>, levels: &[ReasoningLevel]) -> Vec<Model> {
    for entry in listed {
        if models.iter().any(|m| m.id == entry.id) {
            continue;
        }
        models.push(Model {
            provider: entry
                .owner
                .as_deref()
                .filter(|owner| *owner != "anthropic")
                .map(|owner| ModelProvider {
                    id: owner.to_owned(),
                    name: provider_name(owner),
                }),
            id: entry.id,
            label: entry.label,
            description: None,
            reasoning_levels: levels.to_vec(),
            options: Vec::new(),
            default: false,
        });
    }
    models
}

pub(crate) async fn extend(
    data_dir: &Path,
    harness: HarnessId,
    levels: &[ReasoningLevel],
    models: Vec<Model>,
) -> Vec<Model> {
    if harness != HarnessId::ClaudeCode {
        return models;
    }
    let mut listed = match active_claude_endpoint(data_dir) {
        Some(endpoint) => endpoint_models(&endpoint).await,
        None => Vec::new(),
    };
    listed.extend(extra_models(data_dir, harness));
    merge(models, listed, levels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const LEVELS: &[ReasoningLevel] = &[
        ReasoningLevel::Low,
        ReasoningLevel::Medium,
        ReasoningLevel::High,
        ReasoningLevel::XHigh,
        ReasoningLevel::Max,
    ];

    fn builtin(id: &str) -> Model {
        Model {
            id: id.into(),
            label: id.into(),
            description: None,
            provider: None,
            reasoning_levels: vec![ReasoningLevel::Low, ReasoningLevel::Ultrathink],
            options: Vec::new(),
            default: true,
        }
    }

    fn write_key_account(dir: &Path, id: &str, base_url: Option<&str>) {
        let accounts = dir.join("agent-accounts");
        std::fs::create_dir_all(accounts.join("claude-code")).unwrap();
        std::fs::write(accounts.join("active-claude-key"), id).unwrap();
        let mut credentials = serde_json::json!({"type": "apiKey", "key": "sk-test-secret"});
        if let Some(url) = base_url {
            credentials["baseUrl"] = url.into();
        }
        std::fs::write(
            accounts.join("claude-code").join(format!("{id}.json")),
            serde_json::json!({"id": id, "credentials": credentials}).to_string(),
        )
        .unwrap();
    }

    async fn serve(pages: Vec<serde_json::Value>, status: u16) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (hits_in, requests_in) = (hits.clone(), requests.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let n = hits_in.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0u8; 8192];
                let read = socket.read(&mut buf).await.unwrap_or(0);
                requests_in
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..read]).into_owned());
                let body = pages.get(n).or(pages.last()).cloned().unwrap_or_default().to_string();
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        (base, hits, requests)
    }

    #[test]
    fn only_an_api_key_account_with_a_custom_endpoint_is_used() {
        let dir = tempfile::tempdir().unwrap();
        assert!(active_claude_endpoint(dir.path()).is_none());
        write_key_account(dir.path(), "k1", None);
        assert!(active_claude_endpoint(dir.path()).is_none());
        write_key_account(dir.path(), "k1", Some("https://api.anthropic.com"));
        assert!(active_claude_endpoint(dir.path()).is_none());
        write_key_account(dir.path(), "k1", Some("https://proxy.example/"));
        let endpoint = active_claude_endpoint(dir.path()).unwrap();
        assert_eq!(endpoint.base_url, "https://proxy.example");
        assert!(!format!("{endpoint:?}").contains("sk-test-secret"));
        std::fs::write(dir.path().join("agent-accounts/active-claude-key"), "../k1").unwrap();
        assert!(active_claude_endpoint(dir.path()).is_none());
    }

    #[test]
    fn endpoint_models_join_the_builtins_with_claude_effort_levels() {
        let (page, _) = parse_page(&serde_json::json!({"data": [
            {"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "owned_by": "anthropic"},
            {"id": "claude-opus-5", "display_name": "Claude Opus 5", "owned_by": "anthropic"},
            {"id": "deepseek-flash", "display_name": "deepseek-v4.1-flash", "owned_by": "ollama"},
            {"id": "deepseek-flash"},
            {"id": ""},
        ]}));
        let merged = merge(vec![builtin("claude-opus-5-5")], page, LEVELS);
        let ids: Vec<&str> = merged.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["claude-opus-5-5", "claude-opus-5", "deepseek-flash"]);
        assert_eq!(merged[0], builtin("claude-opus-5-5"));
        assert_eq!(merged[1].label, "Claude Opus 5");
        assert_eq!(merged[1].provider, None);
        assert_eq!(merged[2].label, "deepseek-v4.1-flash");
        assert_eq!(merged[2].provider.as_ref().map(|p| p.name.as_str()), Some("Ollama"));
        assert_eq!(merged[2].reasoning_levels, LEVELS);
        assert!(!merged[2].default);
    }

    #[test]
    fn extra_models_come_from_the_device_setting() {
        let dir = tempfile::tempdir().unwrap();
        assert!(extra_models(dir.path(), HarnessId::ClaudeCode).is_empty());
        std::fs::write(dir.path().join(EXTRA_MODELS_FILE), "not json").unwrap();
        assert!(extra_models(dir.path(), HarnessId::ClaudeCode).is_empty());
        std::fs::write(
            dir.path().join(EXTRA_MODELS_FILE),
            r#"{"claude-code": ["alias-a", {"id": "alias-b", "label": "Alias B"}, 3, ""], "codex": ["x"]}"#,
        )
        .unwrap();
        let listed = extra_models(dir.path(), HarnessId::ClaudeCode);
        assert_eq!(
            listed.iter().map(|l| (l.id.as_str(), l.label.as_str())).collect::<Vec<_>>(),
            [("alias-a", "alias-a"), ("alias-b", "Alias B")]
        );
    }

    #[tokio::test]
    async fn the_list_is_fetched_with_the_key_paged_and_cached() {
        let (base, hits, requests) = serve(
            vec![
                serde_json::json!({"data": [{"id": "m1"}], "has_more": true, "last_id": "m1"}),
                serde_json::json!({"data": [{"id": "m2"}], "has_more": false, "last_id": "m2"}),
            ],
            200,
        )
        .await;
        let endpoint = Endpoint { base_url: base, key: "sk-test-secret".into() };
        let ids = |l: Vec<Listed>| l.into_iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(endpoint_models(&endpoint).await), ["m1", "m2"]);
        assert_eq!(ids(endpoint_models(&endpoint).await), ["m1", "m2"]);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        let requests = requests.lock().unwrap();
        assert!(requests[0].starts_with("GET /v1/models?limit=1000 "));
        assert!(requests[0].to_ascii_lowercase().contains("x-api-key: sk-test-secret"));
        assert!(requests[1].starts_with("GET /v1/models?limit=1000&after_id=m1 "));
    }

    #[tokio::test]
    async fn a_failing_endpoint_leaves_the_builtin_catalog() {
        let (base, _, _) = serve(vec![serde_json::json!({"error": "forbidden"})], 403).await;
        let dir = tempfile::tempdir().unwrap();
        write_key_account(dir.path(), "k2", Some(&base));
        let models = extend(dir.path(), HarnessId::ClaudeCode, LEVELS, vec![builtin("claude-opus-5-5")]).await;
        assert_eq!(models, vec![builtin("claude-opus-5-5")]);
        std::fs::write(dir.path().join(EXTRA_MODELS_FILE), r#"{"claude-code": ["alias-a"]}"#).unwrap();
        let models = extend(dir.path(), HarnessId::ClaudeCode, LEVELS, vec![builtin("claude-opus-5-5")]).await;
        assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["claude-opus-5-5", "alias-a"]);
        let codex = extend(dir.path(), HarnessId::Codex, LEVELS, vec![builtin("gpt")]).await;
        assert_eq!(codex, vec![builtin("gpt")]);
    }

    #[tokio::test]
    async fn an_unreachable_endpoint_does_not_hold_the_catalog_up() {
        let endpoint = Endpoint { base_url: "http://127.0.0.1:9".into(), key: "k".into() };
        let started = Instant::now();
        assert!(endpoint_models(&endpoint).await.is_empty());
        assert!(started.elapsed() < FIRST_WAIT + Duration::from_secs(1));
    }
}
