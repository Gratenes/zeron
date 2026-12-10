use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::muse::OWN_LOGIN;
use super::super::*;
use crate::registry::RunEnvironment;

const TOKEN_ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";
const STORE_ENV: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";

/// The access token a Claude run was given: in its login folder (where the
/// CLI finds it), or in its environment on macOS.
fn run_token(request: &zeron_proto::RunRequest) -> Option<String> {
    if let Some(dir) = request.env.get(STORE_ENV) {
        let creds = read_json(&Path::new(dir).join(".credentials.json"))?;
        return str_field(&creds["claudeAiOauth"], "accessToken");
    }
    request.env.get(TOKEN_ENV).cloned()
}

fn config(root: &Path) -> AgentAccountsConfig {
    AgentAccountsConfig {
        data_dir: root.join("data"),
        claude_config_dir: root.join("claude"),
        claude_config_file: root.join("claude.json"),
        codex_home: root.join("codex"),
        cursor_sdk_auth_file: root.join("cursor-sdk").join("auth.json"),
        claude_keychain_service: None,
        antigravity_home: Some(root.join("gemini")),
        antigravity_keychain: false,
        ..AgentAccountsConfig::isolated(root)
    }
}

fn write_live_claude(root: &Path, uuid: &str, email: &str) {
    let config = config(root);
    std::fs::create_dir_all(&config.claude_config_dir).unwrap();
    std::fs::write(
        &config.claude_config_file,
        serde_json::json!({ "oauthAccount": { "accountUuid": uuid, "emailAddress": email } }).to_string(),
    )
    .unwrap();
    std::fs::write(
        config.claude_creds_file(),
        serde_json::json!({ "claudeAiOauth": { "accessToken": "live-token", "refreshToken": "live-rt", "expiresAt": now_ms() + 3_600_000 } })
            .to_string(),
    )
    .unwrap();
}

fn claude_slot(uuid: &str, email: &str, access: &str, expires_at: i64) -> Slot {
    Slot {
        id: slot_id_for(HarnessId::ClaudeCode, uuid),
        harness: HarnessId::ClaudeCode,
        account_key: uuid.into(),
        profile: SlotProfile {
            email: email.into(),
            display_name: None,
            organization: None,
            plan: None,
            auth_kind: AgentAuthKind::Oauth,
        },
        credentials: serde_json::json!({ "claudeAiOauth": {
            "accessToken": access, "refreshToken": format!("rt-{access}"), "expiresAt": expires_at,
        }}),
        claude_config: Some(serde_json::json!({ "oauthAccount": { "accountUuid": uuid, "emailAddress": email } })),
        saved_at: now_ms(),
        created_at: None,
        store_key: None,
        credentials_verified: true,
        source_fingerprint: None,
    }
}

fn request() -> zeron_proto::RunRequest {
    serde_json::from_str(
        r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#,
    )
    .unwrap()
}

struct Device {
    _tmp: tempfile::TempDir,
    accounts: AgentAccounts,
    live: String,
    saved: String,
}

fn device() -> Device {
    let tmp = tempfile::tempdir().unwrap();
    let accounts = AgentAccounts::new(config(tmp.path()));
    write_live_claude(tmp.path(), "acct-a", "a@example.com");
    let live = claude_slot("acct-a", "a@example.com", "live-token", now_ms() + 3_600_000);
    let saved = claude_slot("acct-b", "b@example.com", "at-b", now_ms() + 3_600_000);
    accounts.write_slot(&live).unwrap();
    accounts.write_slot(&saved).unwrap();
    Device { _tmp: tmp, accounts, live: live.id, saved: saved.id }
}

fn row(id: &str, kind: AgentAuthKind) -> AgentAccount {
    serde_json::from_value(serde_json::json!({
        "id": id, "harness": "claude-code", "email": null, "planLabel": null, "active": false,
        "authKind": match kind { AgentAuthKind::Oauth => "oauth", AgentAuthKind::ApiKey => "api-key" },
        "switchable": true,
    }))
    .unwrap()
}

async fn fixed_server(status: &'static str, body: &'static str) -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = vec![0u8; 16 * 1024];
            let _ = socket.read(&mut request).await;
            counter.fetch_add(1, Ordering::SeqCst);
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    (url, hits)
}

async fn prepared(env: &PinRunEnvironment, chat: &str) -> Result<zeron_proto::RunRequest, String> {
    let mut request = request();
    env.prepare(HarnessId::ClaudeCode, Some(chat), &mut request).await?;
    Ok(request)
}

#[tokio::test]
async fn custom_claude_endpoint_follows_the_selected_key() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    let snapshot = d.accounts.add_key_at(HarnessId::ClaudeCode, "anthropic", "test-gateway-key", Some("Gateway"), Some("https://gateway.example/claude/")).await.unwrap();
    let active = snapshot.accounts.iter().find(|row| row.harness == HarnessId::ClaudeCode && row.active).unwrap();
    assert_eq!(active.auth_kind, Some(AgentAuthKind::ApiKey));
    let run = prepared(&env, "chat").await.unwrap();
    assert_eq!(run.env["ANTHROPIC_API_KEY"], "test-gateway-key");
    assert_eq!(run.env["ANTHROPIC_BASE_URL"], "https://gateway.example/claude");
    d.accounts.set_pin(HarnessId::ClaudeCode, "pinned", Some(&d.live));
    let pinned = prepared(&env, "pinned").await.unwrap();
    assert_eq!(pinned.env[TOKEN_ENV], "live-token");
    assert!(!pinned.env.contains_key("ANTHROPIC_BASE_URL"));
    d.accounts.forget(HarnessId::ClaudeCode, &active.id).await.unwrap();
    assert!(prepared(&env, "chat").await.unwrap().env.is_empty());
}

#[tokio::test]
async fn a_pinned_claude_chat_runs_on_its_saved_accounts_token_and_the_live_login_stays() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&d.saved));
    let live_before = std::fs::read(config(d._tmp.path()).claude_creds_file()).unwrap();
    let run = prepared(&env, "c1").await.unwrap();
    assert_eq!(run_token(&run).as_deref(), Some("at-b"));
    assert_eq!(std::fs::read(config(d._tmp.path()).claude_creds_file()).unwrap(), live_before, "the live login is never touched");
    assert!(prepared(&env, "c2").await.unwrap().env.is_empty());
    let mut titles = request();
    env.prepare(HarnessId::ClaudeCode, None, &mut titles).await.unwrap();
    assert!(titles.env.is_empty());
    // Never over what another provider set.
    let key = if cfg!(target_os = "macos") { TOKEN_ENV } else { STORE_ENV };
    let mut set = request();
    set.env.insert(key.into(), "broker".into());
    env.prepare(HarnessId::ClaudeCode, Some("c1"), &mut set).await.unwrap();
    assert_eq!(set.env[key], "broker");
}

#[tokio::test]
async fn a_chat_pinned_to_the_live_login_or_a_gone_account_runs_as_without_a_pin() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    d.accounts.set_pin(HarnessId::ClaudeCode, "live", Some(&d.live));
    d.accounts.set_pin(HarnessId::ClaudeCode, "gone", Some("no-such-account"));
    for chat in ["live", "gone"] {
        assert!(prepared(&env, chat).await.unwrap().env.is_empty(), "{chat}");
        assert_eq!(env.credential(HarnessId::ClaudeCode, Some(chat)).await.as_deref(), Some("live"), "{chat}");
    }
}

#[tokio::test]
async fn the_run_credential_follows_the_pin_so_a_parked_session_is_replaced() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    // Never pinned: it runs on the live login, as it would without a pin.
    assert_eq!(env.credential(HarnessId::ClaudeCode, Some("c1")).await.as_deref(), Some("live"));
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&d.saved));
    let pinned = env.credential(HarnessId::ClaudeCode, Some("c1")).await.expect("a credential");
    assert!(pinned.starts_with(if cfg!(target_os = "macos") { "claude:" } else { "login:" }), "{pinned}");
    assert_eq!(env.credential(HarnessId::ClaudeCode, Some("c1")).await, Some(pinned.clone()), "stable");
    // A token refreshed since is another credential where the token is what
    // the chat holds (macOS); in a login folder the CLI refreshes for itself,
    // and a refresh is no change of account.
    let mut slot = d.accounts.read_slot(HarnessId::ClaudeCode, &d.saved).unwrap();
    slot.credentials["claudeAiOauth"]["accessToken"] = "at-b2".into();
    slot.credentials["claudeAiOauth"]["expiresAt"] = (now_ms() + 7_200_000).into();
    d.accounts.write_slot(&slot).unwrap();
    let after = env.credential(HarnessId::ClaudeCode, Some("c1")).await;
    if cfg!(target_os = "macos") {
        assert_ne!(after, Some(pinned));
    } else {
        assert_eq!(after, Some(pinned));
    }
    // A pin taken back moves it to the live login.
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", None);
    assert_eq!(env.credential(HarnessId::ClaudeCode, Some("c1")).await.as_deref(), Some("live"));
    assert!(prepared(&env, "c1").await.unwrap().env.is_empty());
    assert!(d.accounts.pins().is_empty(), "a taken-back pin isn't listed");
    // A chat never pinned stays on the live login after another's pin goes.
    assert_eq!(env.credential(HarnessId::ClaudeCode, Some("c9")).await.as_deref(), Some("live"));
}

#[tokio::test]
async fn a_token_about_to_expire_is_refreshed_first_and_kept_in_its_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let (token_url, hits) =
        fixed_server("200 OK", r#"{"access_token":"fresh","refresh_token":"rt-new","expires_in":3600}"#).await;
    let endpoints = ProbeEndpoints { claude_token: token_url, ..Default::default() };
    let accounts = AgentAccounts::with_endpoints(config(tmp.path()), endpoints, Default::default());
    write_live_claude(tmp.path(), "acct-a", "a@example.com");
    let saved = claude_slot("acct-b", "b@example.com", "at-b", now_ms() + 60_000);
    accounts.write_slot(&saved).unwrap();
    accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&saved.id));
    let env = PinRunEnvironment(accounts.clone());
    let run = prepared(&env, "c1").await.unwrap();
    assert_eq!(run_token(&run).as_deref(), Some("fresh"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let slot = accounts.read_slot(HarnessId::ClaudeCode, &saved.id).unwrap();
    assert_eq!(slot.credentials["claudeAiOauth"]["refreshToken"], "rt-new", "the slot holds the rotated pair");
    // A second run finds a token with time left: no second refresh.
    assert_eq!(run_token(&prepared(&env, "c1").await.unwrap()).as_deref(), Some("fresh"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

/// A device whose pinned account `acct-b` is spent (its refresh is refused)
/// and which has a working saved account `acct-c`; the hook answers `hook`.
async fn spent_pin_device(
    hook: Option<&'static str>,
) -> (tempfile::TempDir, AgentAccounts, Arc<AtomicUsize>) {
    let tmp = tempfile::tempdir().unwrap();
    let (token_url, _) = fixed_server("400 Bad Request", r#"{"error":"invalid_grant"}"#).await;
    let endpoints = ProbeEndpoints { claude_token: token_url, ..Default::default() };
    let accounts = AgentAccounts::with_endpoints(config(tmp.path()), endpoints, Default::default());
    write_live_claude(tmp.path(), "acct-a", "a@example.com");
    accounts.write_slot(&claude_slot("acct-a", "a@example.com", "live-token", now_ms() + 3_600_000)).unwrap();
    let spent = claude_slot("acct-b", "b@example.com", "at-b", now_ms() - 60_000);
    let working = claude_slot("acct-c", "c@example.com", "at-c", now_ms() + 3_600_000);
    accounts.write_slot(&spent).unwrap();
    accounts.write_slot(&working).unwrap();
    accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&spent.id));
    let asked = Arc::new(AtomicUsize::new(0));
    if let Some(answer) = hook {
        let (counter, id) = (asked.clone(), slot_id_for(HarnessId::ClaudeCode, answer));
        let pinning = accounts.clone();
        accounts.set_pin_hook(Arc::new(move |harness, chat| {
            counter.fetch_add(1, Ordering::SeqCst);
            // As a plugin's `preparing` does: answer, and pin the chat there.
            pinning.set_pin(harness, &chat, Some(&id));
            let id = id.clone();
            Box::pin(async move { Some(id) })
        }));
    }
    (tmp, accounts, asked)
}

fn pinned_to(accounts: &AgentAccounts, chat: &str) -> Option<String> {
    accounts.pins().into_iter().find(|p| p.chat == chat).map(|p| p.account)
}

#[tokio::test]
async fn a_chat_pinned_to_a_spent_login_moves_to_the_account_the_plugins_name() {
    let (_tmp, accounts, asked) = spent_pin_device(Some("acct-c")).await;
    let request = prepared(&PinRunEnvironment(accounts.clone()), "c1").await.unwrap();
    assert_eq!(run_token(&request).as_deref(), Some("at-c"));
    assert_eq!(pinned_to(&accounts, "c1"), Some(slot_id_for(HarnessId::ClaudeCode, "acct-c")));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    // The next run just runs there: nothing is asked again.
    let again = prepared(&PinRunEnvironment(accounts), "c1").await.unwrap();
    assert_eq!(run_token(&again).as_deref(), Some("at-c"));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_chat_pinned_to_a_spent_login_runs_on_the_live_login_when_nothing_else_works() {
    // No plugin to ask.
    let (_tmp, accounts, _) = spent_pin_device(None).await;
    let env = PinRunEnvironment(accounts.clone());
    assert!(prepared(&env, "c1").await.unwrap().env.is_empty());
    assert_eq!(pinned_to(&accounts, "c1"), None);
    assert_eq!(env.credential(HarnessId::ClaudeCode, Some("c1")).await.as_deref(), Some("live"));
}

#[tokio::test]
async fn a_plugin_answering_the_spent_login_again_leaves_the_chat_on_the_live_login() {
    let (_tmp, accounts, asked) = spent_pin_device(Some("acct-b")).await;
    let env = PinRunEnvironment(accounts.clone());
    assert!(prepared(&env, "c1").await.unwrap().env.is_empty());
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(pinned_to(&accounts, "c1"), None, "the dead login is not pinned again");
}

#[tokio::test]
async fn a_spent_login_no_longer_fails_the_run() {
    // A login whose refresh was refused is no Err for the run: the words said "pin this chat
    // to another account", and nothing the user could do reached the pin.
    // (A spent login is flagged on the first refusal, and not asked again.)
    let (_tmp, accounts, _) = spent_pin_device(None).await;
    assert!(prepared(&PinRunEnvironment(accounts), "c1").await.is_ok());
}

#[tokio::test]
async fn a_login_already_flagged_as_needing_sign_in_is_not_refreshed_again() {
    let tmp = tempfile::tempdir().unwrap();
    let (token_url, hits) = fixed_server("400 Bad Request", r#"{"error":"invalid_grant"}"#).await;
    let endpoints = ProbeEndpoints { claude_token: token_url, ..Default::default() };
    let accounts = AgentAccounts::with_endpoints(config(tmp.path()), endpoints, Default::default());
    write_live_claude(tmp.path(), "acct-a", "a@example.com");
    let spent = claude_slot("acct-b", "b@example.com", "at-b", now_ms() - 60_000);
    accounts.write_slot(&spent).unwrap();
    // The first start finds the refusal; the pin falls back, and the next
    // chat on the same login doesn't go to the network again.
    assert!(accounts.pin_run(HarnessId::ClaudeCode, &spent.id).await.is_err());
    assert!(accounts.slot_needs_signin(HarnessId::ClaudeCode, &spent.id));
    let after_first = hits.load(Ordering::SeqCst);
    assert!(accounts.pin_run(HarnessId::ClaudeCode, &spent.id).await.is_err());
    assert_eq!(hits.load(Ordering::SeqCst), after_first, "a refused login was asked to refresh again");
}

#[tokio::test]
async fn a_run_refused_its_login_flags_the_account_and_its_chat_falls_back_without_asking_the_network() {
    let tmp = tempfile::tempdir().unwrap();
    // A refresh endpoint that would say yes: only the flag can stop the start.
    let (token_url, hits) = fixed_server("200 OK", r#"{"access_token":"at-new","refresh_token":"rt-new","expires_in":28800}"#).await;
    let endpoints = ProbeEndpoints { claude_token: token_url, ..Default::default() };
    let accounts = AgentAccounts::with_endpoints(config(tmp.path()), endpoints, Default::default());
    write_live_claude(tmp.path(), "acct-a", "a@example.com");
    let saved = claude_slot("acct-b", "b@example.com", "at-b", now_ms() + 3_600_000);
    accounts.write_slot(&saved).unwrap();
    accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&saved.id));
    let env = PinRunEnvironment(accounts.clone());
    let credential = env.credential(HarnessId::ClaudeCode, Some("c1")).await.unwrap();
    assert!(!accounts.slot_needs_signin(HarnessId::ClaudeCode, &saved.id));
    // The CLI on that login is refused (`authentication_failed`).
    env.run_refused(HarnessId::ClaudeCode, &credential).await;
    let asked = hits.load(Ordering::SeqCst);
    if cfg!(target_os = "macos") {
        // An env token isn't a login the CLI can lose: nothing to flag here.
        return;
    }
    assert!(accounts.slot_needs_signin(HarnessId::ClaudeCode, &saved.id));
    // The next start moves off it, and never asks the network.
    assert!(prepared(&env, "c1").await.unwrap().env.is_empty());
    assert_eq!(pinned_to(&accounts, "c1"), None);
    assert_eq!(hits.load(Ordering::SeqCst), asked);
}

#[tokio::test]
async fn only_a_run_on_a_saved_accounts_login_flags_anything() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    for credential in ["live", "rotation:acct-b:live", "login:no-such-slot", "claude:abcdef", "something"] {
        env.run_refused(HarnessId::ClaudeCode, credential).await;
    }
    env.run_refused(HarnessId::Codex, &format!("login:{}", d.saved)).await;
    assert!(!d.accounts.slot_needs_signin(HarnessId::ClaudeCode, &d.saved));
    assert!(!d.accounts.slot_needs_signin(HarnessId::ClaudeCode, &d.live));
}

#[tokio::test]
async fn a_persons_choice_pins_the_chat_and_survives_a_restart() {
    let d = device();
    let pin = d.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", Some(&d.saved)).await.unwrap();
    assert_eq!((pin.account.as_deref(), pin.by_user), (Some(d.saved.as_str()), true));
    assert_eq!(d.accounts.chat_account_pin(HarnessId::ClaudeCode, "c1"), pin);
    // It runs on that account from its next turn.
    let env = PinRunEnvironment(d.accounts.clone());
    assert_eq!(run_token(&prepared(&env, "c1").await.unwrap()).as_deref(), Some("at-b"));
    // A pin a plugin made is not the person's.
    d.accounts.set_pin(HarnessId::ClaudeCode, "c2", Some(&d.saved));
    assert!(!d.accounts.chat_account_pin(HarnessId::ClaudeCode, "c2").by_user);
    // Both are kept across a restart, with who chose them.
    let again = AgentAccounts::new(config(d._tmp.path()));
    assert!(again.chat_account_pin(HarnessId::ClaudeCode, "c1").by_user);
    assert!(!again.chat_account_pin(HarnessId::ClaudeCode, "c2").by_user);
    assert_eq!(again.pins().iter().filter(|p| p.by_user).count(), 1);
}

#[tokio::test]
async fn a_chat_cant_be_pinned_to_a_login_that_needs_signing_in_or_that_isnt_there() {
    let d = device();
    let dead = claude_slot("acct-dead", "dead@example.com", "at-dead", now_ms() + 3_600_000);
    d.accounts.write_slot(&dead).unwrap();
    d.accounts.note_signin_failure(HarnessId::ClaudeCode, &dead, ProbeError::Unauthorized { status: 400 });
    let err = d.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", Some(&dead.id)).await.unwrap_err().to_string();
    assert!(err.contains("dead@example.com") && err.contains("signing in again"), "{err}");
    let gone = d.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", Some("no-such")).await.unwrap_err().to_string();
    assert!(gone.contains("no longer exists"), "{gone}");
    assert_eq!(d.accounts.chat_account_pin(HarnessId::ClaudeCode, "c1"), zeron_proto::ChatAccountPin::default());
    // An agent with no way to run a chat on another account says so.
    assert!(d.accounts.pin_chat_account(HarnessId::Codex, "c1", Some("x")).await.is_err());
}

#[tokio::test]
async fn automatic_takes_the_pin_back_and_the_plugins_place_the_chat_again() {
    let d = device();
    d.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", Some(&d.saved)).await.unwrap();
    // A plugin that pins: it answers the live account and pins the chat there.
    let (live, pinning) = (d.live.clone(), d.accounts.clone());
    d.accounts.set_pin_hook(Arc::new(move |harness, chat| {
        pinning.set_pin(harness, &chat, Some(&live));
        let live = live.clone();
        Box::pin(async move { Some(live) })
    }));
    let pin = d.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", None).await.unwrap();
    assert_eq!((pin.account.as_deref(), pin.by_user), (Some(d.live.as_str()), false));
    // With nothing to place it the chat is on rotation or the live login.
    let bare = device();
    let pin = bare.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", Some(&bare.saved)).await.unwrap();
    assert!(pin.by_user);
    let pin = bare.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", None).await.unwrap();
    assert_eq!(pin, zeron_proto::ChatAccountPin::default());
    assert_eq!(
        PinRunEnvironment(bare.accounts.clone()).credential(HarnessId::ClaudeCode, Some("c1")).await.as_deref(),
        Some("live"),
        "a taken-back pin moves a parked session to the live login"
    );
}

#[tokio::test]
async fn switching_the_account_in_use_takes_back_pins_to_logins_that_need_signing_in() {
    let d = device();
    let dead = slot_id_for(HarnessId::ClaudeCode, "acct-dead");
    d.accounts.set_pin(HarnessId::ClaudeCode, "stuck", Some(&dead));
    d.accounts.set_pin(HarnessId::ClaudeCode, "fine", Some(&d.saved));
    let mut dead_row = row(&dead, AgentAuthKind::Oauth);
    dead_row.needs_signin = true;
    let ok_row = row(&d.saved, AgentAuthKind::Oauth);
    d.accounts.unpin_signed_out(HarnessId::ClaudeCode, &[dead_row, ok_row]);
    assert_eq!(pinned_to(&d.accounts, "stuck"), None);
    assert_eq!(pinned_to(&d.accounts, "fine"), Some(d.saved.clone()));
}

#[tokio::test]
async fn pins_survive_a_restart() {
    let d = device();
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&d.saved));
    d.accounts.set_pin(HarnessId::ClaudeCode, "c2", Some(&d.live));
    d.accounts.set_pin(HarnessId::ClaudeCode, "c2", None);
    let again = AgentAccounts::new(config(d._tmp.path()));
    let pins = again.pins();
    assert_eq!(pins.len(), 1, "{pins:?}");
    assert_eq!((pins[0].chat.as_str(), pins[0].account.as_str()), ("c1", d.saved.as_str()));
    assert_eq!(
        PinRunEnvironment(again).credential(HarnessId::ClaudeCode, Some("c2")).await.as_deref(),
        Some("live"),
        "a taken-back pin is remembered too"
    );
}

#[tokio::test]
async fn a_chats_first_run_asks_the_hook_once_and_a_pinned_chat_isnt_asked() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    let asked = Arc::new(AtomicUsize::new(0));
    let (counter, saved) = (asked.clone(), d.saved.clone());
    d.accounts.set_pin_hook(Arc::new(move |harness, chat| {
        counter.fetch_add(1, Ordering::SeqCst);
        let answer = (harness == HarnessId::ClaudeCode && chat == "c1").then(|| saved.clone());
        Box::pin(async move { answer })
    }));
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&d.saved));
    assert_eq!(run_token(&prepared(&env, "c1").await.unwrap()).as_deref(), Some("at-b"));
    assert_eq!(asked.load(Ordering::SeqCst), 0, "a pinned chat isn't asked");
    assert!(prepared(&env, "c2").await.unwrap().env.is_empty());
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    let mut other = request();
    env.prepare(HarnessId::Codex, Some("c2"), &mut other).await.unwrap();
    env.prepare(HarnessId::ClaudeCode, None, &mut other).await.unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_hooks_account_runs_the_chat_when_nothing_pinned_it_yet() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    let saved = d.saved.clone();
    let accounts = d.accounts.clone();
    d.accounts.set_pin_hook(Arc::new(move |harness, chat| {
        accounts.set_pin(harness, &chat, Some(&saved));
        let saved = saved.clone();
        Box::pin(async move { Some(saved) })
    }));
    assert_eq!(run_token(&prepared(&env, "c1").await.unwrap()).as_deref(), Some("at-b"));
    assert_eq!(d.accounts.pins()[0].chat, "c1");
}

#[tokio::test]
async fn only_oauth_logins_of_a_harness_with_a_mechanism_can_be_pinned() {
    let d = device();
    assert_eq!(d.accounts.pin_mechanism(&row(&d.saved, AgentAuthKind::Oauth)), Some(if cfg!(target_os = "macos") { "env" } else { "login-dir" }));
    assert_eq!(d.accounts.pin_mechanism(&row(&d.saved, AgentAuthKind::ApiKey)), None, "an API key bills per token");
    assert_eq!(d.accounts.pin_mechanism(&row("not-saved", AgentAuthKind::Oauth)), None);
    let mut codex = row(&d.saved, AgentAuthKind::Oauth);
    codex.harness = HarnessId::Codex;
    assert_eq!(d.accounts.pin_mechanism(&codex), None, "no per-chat mechanism yet");
}

#[cfg(unix)]
#[tokio::test]
async fn a_pinned_muse_chat_runs_on_its_accounts_own_config_root() {
    let tmp = tempfile::tempdir().unwrap();
    let config = config(tmp.path());
    std::fs::create_dir_all(config.muse_config_root.join("muse")).unwrap();
    let accounts = AgentAccounts::new(config);
    let slot = Slot {
        id: "m1".into(),
        harness: HarnessId::Muse,
        account_key: "m1".into(),
        profile: SlotProfile {
            email: "m@example.com".into(),
            display_name: None,
            organization: None,
            plan: None,
            auth_kind: AgentAuthKind::Oauth,
        },
        credentials: serde_json::json!({}),
        claude_config: None,
        saved_at: now_ms(),
        created_at: None,
        store_key: None,
        credentials_verified: false,
        source_fingerprint: None,
    };
    accounts.write_slot(&slot).unwrap();
    let env = PinRunEnvironment(accounts.clone());
    let mut row = row("m1", AgentAuthKind::Oauth);
    row.harness = HarnessId::Muse;
    assert_eq!(accounts.pin_mechanism(&row), Some("root"));
    accounts.set_pin(HarnessId::Muse, "c1", Some("m1"));
    let mut run = request();
    env.prepare(HarnessId::Muse, Some("c1"), &mut run).await.unwrap();
    let root = run.env.get("XDG_CONFIG_HOME").expect("its own root");
    assert!(root.contains("m1"), "{root}");
    assert_eq!(env.credential(HarnessId::Muse, Some("c1")).await.as_deref(), Some("m1"));
    assert_eq!(env.credential(HarnessId::Muse, Some("c2")).await.as_deref(), Some(OWN_LOGIN));
}

#[tokio::test]
async fn a_run_that_cannot_refresh_a_pinned_login_flags_it_as_needing_sign_in() {
    let tmp = tempfile::tempdir().unwrap();
    let (token_url, _) = fixed_server("400 Bad Request", r#"{"error":"invalid_grant"}"#).await;
    let endpoints = ProbeEndpoints { claude_token: token_url, ..Default::default() };
    let accounts = AgentAccounts::with_endpoints(config(tmp.path()), endpoints, Default::default());
    write_live_claude(tmp.path(), "acct-a", "a@example.com");
    let spent = claude_slot("acct-b", "b@example.com", "at-b", now_ms() - 60_000);
    accounts.write_slot(&spent).unwrap();
    assert!(!accounts.slot_needs_signin(HarnessId::ClaudeCode, &spent.id));
    accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&spent.id));
    // The chat isn't stopped: it moves off the dead login (nothing to move
    // to here, so the live one).
    assert!(prepared(&PinRunEnvironment(accounts.clone()), "c1").await.unwrap().env.is_empty());
    assert!(accounts.slot_needs_signin(HarnessId::ClaudeCode, &spent.id));
    assert!(!accounts.slot_needs_signin(HarnessId::ClaudeCode, "no-such-slot"));
}

#[tokio::test]
async fn an_outage_during_a_refresh_does_not_flag_the_login() {
    let tmp = tempfile::tempdir().unwrap();
    let (token_url, _) = fixed_server("503 Service Unavailable", "{}").await;
    let endpoints = ProbeEndpoints { claude_token: token_url, ..Default::default() };
    let accounts = AgentAccounts::with_endpoints(config(tmp.path()), endpoints, Default::default());
    write_live_claude(tmp.path(), "acct-a", "a@example.com");
    let slot = claude_slot("acct-b", "b@example.com", "at-b", now_ms() - 60_000);
    accounts.write_slot(&slot).unwrap();
    accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&slot.id));
    // Where the CLI refreshes for itself (a login folder) the run starts
    // and the CLI tries; where the token is the chat's own it can't start.
    let started = prepared(&PinRunEnvironment(accounts.clone()), "c1").await;
    assert_eq!(started.is_ok(), !cfg!(target_os = "macos"));
    assert!(!accounts.slot_needs_signin(HarnessId::ClaudeCode, &slot.id));
    // An outage says nothing of the login: the pin stays for the next try.
    assert_eq!(pinned_to(&accounts, "c1"), Some(slot.id.clone()));
}

#[tokio::test]
async fn a_pin_to_an_account_a_limit_reply_reported_full_is_passed_over_until_it_resets() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    // c1: a plugin's (automatic) pin; c2: the person's own choice.
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&d.saved));
    d.accounts.pin_chat_account(HarnessId::ClaudeCode, "c2", Some(&d.saved)).await.unwrap();
    assert_eq!(run_token(&prepared(&env, "c2").await.unwrap()).as_deref(), Some("at-b"));

    // The account's limit reply: full for its 5-hour window, whatever the
    // usage numbers say.
    let resets = chrono::Utc::now() + chrono::Duration::hours(2);
    d.accounts.report_limit_window(HarnessId::ClaudeCode, &d.saved, Some(resets), Some("Session"));

    for chat in ["c1", "c2"] {
        let run = prepared(&env, chat).await.unwrap();
        assert_ne!(run_token(&run).as_deref(), Some("at-b"), "{chat} never runs on the full account");
        assert_eq!(env.credential(HarnessId::ClaudeCode, Some(chat)).await.as_deref(), Some("live"), "{chat}");
    }
    assert_eq!(pinned_to(&d.accounts, "c1"), None, "an automatic pin is taken back");
    assert_eq!(pinned_to(&d.accounts, "c2").as_deref(), Some(d.saved.as_str()), "the person's choice stays");

    // The limit over: the person's pin applies again.
    d.accounts.clear_limits();
    assert_eq!(run_token(&prepared(&env, "c2").await.unwrap()).as_deref(), Some("at-b"));
}

/// WayOfThat a0717ed8 (v66): its pin had been taken back (a row with no
/// account), so its runs went to rotation's account (Emma), while the
/// credential a run is recorded under still said "live". Emma's weekly limit
/// was then pinned on the live account, Emma stayed "healthy", and the retry
/// ran on Emma again. The credential must be the account the run is on.
#[tokio::test]
async fn a_taken_back_pin_runs_and_is_recorded_on_the_same_rotated_account() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    let third = claude_slot("acct-c", "c@example.com", "at-c", now_ms() + 3_600_000);
    d.accounts.write_slot(&third).unwrap();
    d.accounts.set_rotation(HarnessId::ClaudeCode, true).await.unwrap();
    // The live account full: rotation places the chat on a saved one.
    d.accounts.report_limit_window(
        HarnessId::ClaudeCode,
        &d.live,
        Some(chrono::Utc::now() + chrono::Duration::hours(2)),
        Some("Week"),
    );
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", Some(&d.saved));
    d.accounts.set_pin(HarnessId::ClaudeCode, "c1", None);
    assert!(lock(&d.accounts.inner.pins).entry(HarnessId::ClaudeCode, "c1").is_some(), "a taken-back row");

    let run = prepared(&env, "c1").await.unwrap();
    let dir = run.env.get(STORE_ENV).expect("a rotated account's own login folder");
    let credential = env.credential(HarnessId::ClaudeCode, Some("c1")).await.unwrap();
    assert_ne!(credential, "live", "never recorded as the live login it isn't on");
    let slot = credential.strip_prefix("login:").expect("its account's login");
    assert!(dir.ends_with(slot), "{dir} vs {credential}");
}

/// A chat the person pinned to an account runs there even when its usage
/// numbers read full (they can be stale after a reset); only a real limit
/// reply passes over the pin (see the test above).
#[tokio::test]
async fn a_persons_pin_is_not_passed_over_for_usage_numbers_alone() {
    let d = device();
    let env = PinRunEnvironment(d.accounts.clone());
    d.accounts.set_rotation(HarnessId::ClaudeCode, true).await.unwrap();
    d.accounts.pin_chat_account(HarnessId::ClaudeCode, "c1", Some(&d.saved)).await.unwrap();
    lock(&d.accounts.inner.usage).insert(
        usage_key(HarnessId::ClaudeCode, "acct-b"),
        UsageEntry {
            usage: Some(UsageSnapshot {
                windows: vec![AgentUsageWindow {
                    label: "Session".into(),
                    used_fraction: 1.0,
                    resets_at: Some(chrono::Utc::now() + chrono::Duration::hours(2)),
                }],
                plan_label: None,
                codex_reset_credits: None,
            }),
            fetched_at: Some(now_ms()),
            ..Default::default()
        },
    );
    assert_eq!(run_token(&prepared(&env, "c1").await.unwrap()).as_deref(), Some("at-b"));
}
