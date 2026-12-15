use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use tokio::io::AsyncWriteExt as _;
use zeron_proto::{
    AgentAccount, AgentAccountsSnapshot, AgentAuthKind, AgentLoginMode, AgentLoginPoll,
    AgentLoginStart, AgentLoginStatus, HarnessId,
};

use crate::Client;
use crate::catalog::HarnessInfo;
use crate::client::Backend;
use crate::error::{ClientError, Result};
use crate::lock;

const LOGIN_WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);

static RELAYS: LazyLock<Mutex<HashMap<String, tokio::task::JoinHandle<()>>>> =
    LazyLock::new(Default::default);

impl Client {
    pub async fn device_login_start(
        &self,
        device_id: &str,
        harness: &str,
        provider: Option<&str>,
        done_url: &str,
    ) -> Result<AgentLoginStart> {
        let Backend::Live(live) = self.inner.backend() else {
            return Err(ClientError::Unsupported(
                "Signing a computer's agent in needs that computer.".into(),
            ));
        };
        let reply = live
            .relay
            .call(
                device_id,
                zeron_rpc::methods::START_AGENT_LOGIN,
                serde_json::json!({
                    "harness": harness,
                    "provider": provider,
                    "requesterDeviceId": self.device_id(),
                }),
            )
            .await?;
        let start: AgentLoginStart =
            serde_json::from_value(reply).map_err(|e| ClientError::HostError(e.to_string()))?;
        if start.mode == AgentLoginMode::Browser
            && let Some(port) = start.callback_port
            && let Err(err) = self
                .relay_login_callback(device_id, &start.login_id, port, done_url)
                .await
        {
            self.device_login_cancel(device_id, &start.login_id);
            return Err(err);
        }
        Ok(start)
    }

    pub async fn device_login_poll(
        &self,
        device_id: &str,
        login_id: &str,
        done_url: &str,
    ) -> Result<AgentLoginPoll> {
        let Backend::Live(live) = self.inner.backend() else {
            return Err(ClientError::Unsupported("No computer in the demo.".into()));
        };
        let reply = live
            .relay
            .call(
                device_id,
                zeron_rpc::methods::POLL_AGENT_LOGIN,
                serde_json::json!({ "loginId": login_id }),
            )
            .await?;
        let poll: AgentLoginPoll =
            serde_json::from_value(reply).map_err(|e| ClientError::HostError(e.to_string()))?;
        match poll.status {
            AgentLoginStatus::Pending => {
                if let Some(port) = poll.callback_port
                    && !lock(&RELAYS).contains_key(login_id)
                {
                    self.relay_login_callback(device_id, login_id, port, done_url)
                        .await?;
                }
            }
            AgentLoginStatus::Done | AgentLoginStatus::Error => stop_relay(login_id),
        }
        Ok(poll)
    }

    pub async fn device_login_complete(
        &self,
        device_id: &str,
        login_id: &str,
        code: &str,
    ) -> Result<AgentAccountsSnapshot> {
        let snapshot = self
            .accounts_call(
                device_id,
                zeron_rpc::methods::COMPLETE_AGENT_LOGIN,
                serde_json::json!({ "loginId": login_id, "code": code.trim() }),
            )
            .await;
        stop_relay(login_id);
        snapshot
    }

    pub fn device_login_cancel(&self, device_id: &str, login_id: &str) {
        stop_relay(login_id);
        if !matches!(self.inner.backend(), Backend::Live(_)) {
            return;
        }
        let client = self.clone();
        let (device_id, login_id) = (device_id.to_owned(), login_id.to_owned());
        crate::runtime::shared().spawn(async move {
            if let Backend::Live(live) = client.inner.backend() {
                let _ = live
                    .relay
                    .call(
                        &device_id,
                        zeron_rpc::methods::CANCEL_AGENT_LOGIN,
                        serde_json::json!({ "loginId": login_id }),
                    )
                    .await;
            }
        });
    }

    async fn relay_login_callback(
        &self,
        device_id: &str,
        login_id: &str,
        port: u16,
        done_url: &str,
    ) -> Result<()> {
        if !matches!(self.inner.backend(), Backend::Live(_)) {
            return Ok(());
        }
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|_| {
                ClientError::HostError(format!(
                    "Port {port} is in use on this phone, so the sign-in can't come back to it."
                ))
            })?;
        let client = self.clone();
        let requester = self.device_id().to_owned();
        let (device_id, login, done_url) = (
            device_id.to_owned(),
            login_id.to_owned(),
            done_url.to_owned(),
        );
        let task = crate::runtime::shared().spawn(async move {
            let serve = async {
                loop {
                    let Ok((mut socket, _)) = listener.accept().await else {
                        continue;
                    };
                    let Some(path) = crate::provider_login::read_request_target(&mut socket).await
                    else {
                        continue;
                    };
                    if path.starts_with("/favicon") {
                        let _ = socket
                            .write_all(
                                crate::provider_login::http_response("404 Not Found", &[], "")
                                    .as_bytes(),
                            )
                            .await;
                        continue;
                    }
                    let Backend::Live(live) = client.inner.backend() else {
                        return;
                    };
                    let relayed = live
                        .relay
                        .call(
                            &device_id,
                            zeron_rpc::methods::RELAY_AGENT_LOGIN_CALLBACK,
                            serde_json::json!({
                                "loginId": login,
                                "requesterDeviceId": requester,
                                "path": path,
                            }),
                        )
                        .await;
                    let status = relayed
                        .ok()
                        .and_then(|v| v.get("status").and_then(|s| s.as_u64()))
                        .unwrap_or(0);
                    if (200..400).contains(&status) {
                        let _ = socket
                            .write_all(
                                crate::provider_login::http_response(
                                    "302 Found",
                                    &[("Location", &done_url)],
                                    "",
                                )
                                .as_bytes(),
                            )
                            .await;
                        return;
                    }
                    let _ = socket
                        .write_all(
                            crate::provider_login::http_response(
                                "502 Bad Gateway",
                                &[("Content-Type", "text/plain; charset=utf-8")],
                                "The computer didn't accept the sign-in. Go back to Zeron and try again.",
                            )
                            .as_bytes(),
                        )
                        .await;
                }
            };
            let _ = tokio::time::timeout(LOGIN_WAIT, serve).await;
        });
        if let Some(previous) = lock(&RELAYS).insert(login_id.to_owned(), task) {
            previous.abort();
        }
        Ok(())
    }

    pub async fn set_harness_enabled(
        &self,
        device_id: &str,
        harness: &str,
        enabled: bool,
    ) -> Result<Vec<HarnessInfo>> {
        let list = match self.inner.backend() {
            Backend::Demo(demo) => {
                lock(&DEMO_DISABLED).insert(harness.to_owned(), !enabled);
                demo.list_harnesses(device_id).await
            }
            Backend::Live(live) => {
                let reply = live
                    .relay
                    .call(
                        device_id,
                        zeron_rpc::methods::SET_HARNESS_ENABLED,
                        serde_json::json!({ "harness": harness, "enabled": enabled }),
                    )
                    .await?;
                let list: Vec<HarnessInfo> = serde_json::from_value(reply)
                    .map_err(|e| ClientError::HostError(e.to_string()))?;
                list.into_iter().filter(|h| h.id != "mock").collect()
            }
        };
        let list = with_demo_toggles(self.inner.is_demo(), list);
        lock(&self.inner.harness_catalogs).insert(device_id.to_owned(), list.clone());
        self.inner.recompute_workspace();
        Ok(list)
    }

    /// `force_usage` has the computer probe each login's plan usage now
    /// (slower); otherwise it serves its short-lived usage cache, which is
    /// empty until something forced a probe.
    pub async fn device_agent_accounts(
        &self,
        device_id: &str,
        force_usage: bool,
    ) -> Result<AgentAccountsSnapshot> {
        self.accounts_call(
            device_id,
            zeron_rpc::methods::LIST_AGENT_ACCOUNTS,
            serde_json::json!({ "forceUsage": force_usage }),
        )
        .await
    }

    pub async fn device_activate_account(
        &self,
        device_id: &str,
        harness: &str,
        account_id: &str,
    ) -> Result<AgentAccountsSnapshot> {
        if self.inner.is_demo() {
            lock(&DEMO_ACTIVE).insert(harness.to_owned(), account_id.to_owned());
        }
        self.accounts_call(
            device_id,
            zeron_rpc::methods::ACTIVATE_AGENT_ACCOUNT,
            serde_json::json!({ "harness": harness, "accountId": account_id }),
        )
        .await
    }

    pub async fn device_forget_account(
        &self,
        device_id: &str,
        harness: &str,
        account_id: &str,
    ) -> Result<AgentAccountsSnapshot> {
        if self.inner.is_demo() {
            lock(&DEMO_FORGOTTEN).push(account_id.to_owned());
        }
        self.accounts_call(
            device_id,
            zeron_rpc::methods::FORGET_AGENT_ACCOUNT,
            serde_json::json!({ "harness": harness, "accountId": account_id }),
        )
        .await
    }

    /// `SetAgentAccountRotation`: spread new chats of `harness` across that
    /// computer's saved accounts (`enabled`), or run them all on its active
    /// account again. The reply's `rotation` carries the new state.
    pub async fn device_set_account_rotation(
        &self,
        device_id: &str,
        harness: &str,
        enabled: bool,
    ) -> Result<AgentAccountsSnapshot> {
        if self.inner.is_demo() {
            lock(&DEMO_ROTATION).insert(harness.to_owned(), enabled);
        }
        self.accounts_call(
            device_id,
            zeron_rpc::methods::SET_AGENT_ACCOUNT_ROTATION,
            serde_json::json!({ "harness": harness, "enabled": enabled }),
        )
        .await
    }

    /// `AddAgentApiKey`: save an API key as one of `harness`'s accounts on
    /// that computer. `provider` is one of [`zeron_proto::providers::api_key_options`];
    /// `base_url` (Claude Code only) points the key at another Anthropic-compatible
    /// endpoint. The computer checks the key (and the URL) and says what's wrong.
    pub async fn device_add_api_key(
        &self,
        device_id: &str,
        harness: &str,
        provider: &str,
        key: &str,
        name: Option<&str>,
        base_url: Option<&str>,
    ) -> Result<AgentAccountsSnapshot> {
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        let base_url = base_url.map(str::trim).filter(|u| !u.is_empty());
        if key.trim().is_empty() {
            return Err(ClientError::InvalidArgument("empty key".into()));
        }
        if self.inner.is_demo() {
            let id = format!("demo-key-{}", lock(&DEMO_KEYS).len() + 1);
            lock(&DEMO_KEYS).push((
                id,
                harness.to_owned(),
                provider.to_owned(),
                name.map(str::to_owned),
            ));
        }
        let mut params =
            serde_json::json!({ "harness": harness, "provider": provider, "key": key.trim() });
        if let Some(name) = name {
            params["name"] = name.into();
        }
        if let Some(url) = base_url {
            params["baseUrl"] = url.into();
        }
        self.accounts_call(device_id, zeron_rpc::methods::ADD_AGENT_API_KEY, params)
            .await
    }

    /// `RenameAgentAccount`: the name an account (an API key) shows under.
    pub async fn device_rename_account(
        &self,
        device_id: &str,
        harness: &str,
        account_id: &str,
        name: &str,
    ) -> Result<AgentAccountsSnapshot> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ClientError::InvalidArgument("empty account name".into()));
        }
        if self.inner.is_demo() {
            lock(&DEMO_NAMES).insert(account_id.to_owned(), name.to_owned());
        }
        self.accounts_call(
            device_id,
            zeron_rpc::methods::RENAME_AGENT_ACCOUNT,
            serde_json::json!({ "harness": harness, "accountId": account_id, "name": name }),
        )
        .await
    }

    async fn accounts_call(
        &self,
        device_id: &str,
        method: &str,
        params: serde_json::Value,
    ) -> Result<AgentAccountsSnapshot> {
        match self.inner.backend() {
            Backend::Demo(_) => Ok(demo_accounts()),
            Backend::Live(live) => {
                decode_snapshot(live.relay.call(device_id, method, params).await?)
            }
        }
    }
}

/// A computer's account list, skipping rows (a login, a warning) for an
/// agent this build doesn't know rather than failing the whole list — a
/// newer engine may sign in to agents this phone has never heard of.
fn decode_snapshot(reply: serde_json::Value) -> Result<AgentAccountsSnapshot> {
    fn rows<T: serde::de::DeserializeOwned>(value: Option<&serde_json::Value>) -> Vec<T> {
        value
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| T::deserialize(item).ok())
                    .collect()
            })
            .unwrap_or_default()
    }
    if !reply.is_object() {
        return Err(ClientError::HostError(
            "ListAgentAccounts: bad reply".into(),
        ));
    }
    Ok(AgentAccountsSnapshot {
        accounts: rows(reply.get("accounts")),
        warnings: rows(reply.get("warnings")),
        rotation: rows(reply.get("rotation")),
    })
}

fn stop_relay(login_id: &str) {
    if let Some(task) = lock(&RELAYS).remove(login_id) {
        task.abort();
    }
}

static DEMO_DISABLED: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(Default::default);
static DEMO_ACTIVE: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);
static DEMO_FORGOTTEN: LazyLock<Mutex<Vec<String>>> = LazyLock::new(Default::default);
static DEMO_ROTATION: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(Default::default);
/// Demo API keys added: (id, harness, provider, name).
static DEMO_KEYS: LazyLock<Mutex<Vec<(String, String, String, Option<String>)>>> =
    LazyLock::new(Default::default);
static DEMO_NAMES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

pub(crate) fn with_demo_toggles(demo: bool, mut list: Vec<HarnessInfo>) -> Vec<HarnessInfo> {
    if demo {
        let disabled = lock(&DEMO_DISABLED);
        for harness in &mut list {
            if disabled.get(&harness.id).copied().unwrap_or(false) {
                harness.enabled = Some(false);
            }
        }
    }
    list
}

fn demo_accounts() -> AgentAccountsSnapshot {
    let window = |label: &str, used: f32, hours: i64| zeron_proto::AgentUsageWindow {
        label: label.into(),
        used_fraction: used,
        resets_at: Some(chrono::Utc::now() + chrono::Duration::hours(hours)),
    };
    // Each login its own usage, so a switch visibly moves the composer's pill.
    let usage = |id: &str| match id {
        "demo-claude-1" => vec![window("Session", 0.42, 3), window("Week", 0.78, 80)],
        "demo-claude-2" => vec![window("Session", 0.05, 4), window("Week", 0.12, 120)],
        _ => vec![window("5h", 0.93, 1), window("Week", 0.31, 50)],
    };
    let account = |id: &str, harness: HarnessId, email: &str, plan: &str| AgentAccount {
        id: id.into(),
        harness,
        email: Some(email.into()),
        plan_label: Some(plan.into()),
        active: false,
        usage_windows: usage(id),
        codex_reset_credits: None,
        usage_fetched_at: None,
        usage_error: None,
        display_name: None,
        organization: None,
        auth_kind: Some(AgentAuthKind::Oauth),
        switchable: true,
        saved_at: None,
        provider: None,
    };
    let mut accounts = vec![
        account(
            "demo-claude-1",
            HarnessId::ClaudeCode,
            "you@acme.dev",
            "Max",
        ),
        account(
            "demo-claude-2",
            HarnessId::ClaudeCode,
            "you@personal.dev",
            "Pro",
        ),
        account("demo-codex-1", HarnessId::Codex, "you@acme.dev", "Plus"),
    ];
    for (id, harness, provider, name) in lock(&DEMO_KEYS).iter() {
        let Ok(harness) = serde_json::from_value::<HarnessId>(serde_json::json!(harness)) else {
            continue;
        };
        accounts.push(AgentAccount {
            email: None,
            plan_label: None,
            usage_windows: Vec::new(),
            display_name: name.clone(),
            auth_kind: Some(AgentAuthKind::ApiKey),
            provider: Some(provider.clone()),
            ..account(id, harness, "", "")
        });
    }
    let names = lock(&DEMO_NAMES);
    for a in &mut accounts {
        if let Some(name) = names.get(&a.id) {
            a.display_name = Some(name.clone());
        }
    }
    drop(names);
    let forgotten = lock(&DEMO_FORGOTTEN);
    accounts.retain(|a| !forgotten.contains(&a.id));
    let active = lock(&DEMO_ACTIVE);
    for harness in [HarnessId::ClaudeCode, HarnessId::Codex] {
        let key = serde_json::to_value(harness)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let chosen = active.get(&key).cloned();
        let mut picked = false;
        for a in accounts.iter_mut().filter(|a| a.harness == harness) {
            a.active = match &chosen {
                Some(id) => *id == a.id,
                None => !picked,
            };
            picked |= a.active;
        }
    }
    drop(active);
    let enabled = lock(&DEMO_ROTATION);
    let rotation = [HarnessId::ClaudeCode, HarnessId::Codex]
        .into_iter()
        .map(|harness| {
            let key = serde_json::to_value(harness)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let ids: Vec<String> = accounts
                .iter()
                .filter(|a| a.harness == harness)
                .map(|a| a.id.clone())
                .collect();
            let enabled = enabled.get(&key).copied().unwrap_or(false);
            let active = enabled && ids.len() >= 2;
            zeron_proto::AgentAccountRotation {
                harness,
                supported: true,
                enabled,
                active,
                next_account_id: active.then(|| ids[0].clone()),
                accounts: ids,
                chats: Vec::new(),
                note: (!active).then(|| "Needs at least two signed-in accounts".into()),
                skipped: Vec::new(),
            }
        })
        .collect();
    AgentAccountsSnapshot {
        accounts,
        warnings: Vec::new(),
        rotation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_skips_rows_for_unknown_agents() {
        let snapshot = decode_snapshot(serde_json::json!({
            "accounts": [
                { "id": "a", "harness": "claude-code", "email": null, "planLabel": "Max", "active": true },
                { "id": "b", "harness": "from-the-future", "email": null, "planLabel": null, "active": false }
            ],
            "warnings": [
                { "harness": "from-the-future", "message": "?" },
                { "harness": "codex", "message": "Signed out" }
            ]
        }))
        .unwrap();
        assert_eq!(
            snapshot
                .accounts
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["a"]
        );
        assert_eq!(snapshot.warnings.len(), 1);
        assert!(decode_snapshot(serde_json::json!([])).is_err());
    }
}
