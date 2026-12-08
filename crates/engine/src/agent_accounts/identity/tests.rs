//! The live Claude login against a identity file other CLIs write to: a chat's
//! CLI stamping its own account over it must never read as a switch.

use std::path::Path;

use super::super::*;
use super::refresh_token;

fn accounts(root: &Path) -> AgentAccounts {
    accounts_with_profile(root, "http://127.0.0.1:9/never")
}

fn accounts_with_profile(root: &Path, profile_url: &str) -> AgentAccounts {
    let endpoints = ProbeEndpoints {
        claude_token: "http://127.0.0.1:9/never".to_owned(),
        claude_profile: profile_url.to_owned(),
        ..Default::default()
    };
    AgentAccounts::with_endpoints(
        AgentAccountsConfig::isolated(root),
        endpoints,
        Default::default(),
    )
}

/// The CLI's identity file alone: what a sign-in writes, and what a chat's
/// CLI writes too.
fn write_identity(root: &Path, uuid: &str) {
    let config = AgentAccountsConfig::isolated(root);
    std::fs::write(
        &config.claude_config_file,
        serde_json::json!({ "oauthAccount": {
            "accountUuid": uuid, "emailAddress": format!("{uuid}@example.com"),
        } })
        .to_string(),
    )
    .unwrap();
}

fn write_secret(root: &Path, access: &str, refresh: &str) {
    let config = AgentAccountsConfig::isolated(root);
    std::fs::create_dir_all(&config.claude_config_dir).unwrap();
    std::fs::write(
        config.claude_creds_file(),
        serde_json::json!({ "claudeAiOauth": {
            "accessToken": access, "refreshToken": refresh, "expiresAt": now_ms() + 3_600_000,
        } })
        .to_string(),
    )
    .unwrap();
}

/// The engine caches its read of the live secret for a few seconds; a test
/// that changes only the secret drops that cache, as the TTL would.
fn forget_read(accounts: &AgentAccounts) {
    *lock(&accounts.inner.claude_credentials) = None;
}

/// A sign-in: the identity and the secret change together.
fn sign_in(root: &Path, uuid: &str, access: &str, refresh: &str) {
    write_identity(root, uuid);
    write_secret(root, access, refresh);
    // A real sign-in's secret is the account's own: it names it, which is
    // how the engine's ownership check takes it without asking anyone.
    let config = AgentAccountsConfig::isolated(root);
    let mut secret: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(config.claude_creds_file()).unwrap()).unwrap();
    secret["claudeAiOauth"]["accountUuid"] = uuid.into();
    secret["claudeAiOauth"]["emailAddress"] = format!("{uuid}@example.com").into();
    std::fs::write(config.claude_creds_file(), secret.to_string()).unwrap();
}

fn claude_slot(uuid: &str, access: &str, refresh: &str) -> Slot {
    Slot {
        id: slot_id_for(HarnessId::ClaudeCode, uuid),
        harness: HarnessId::ClaudeCode,
        account_key: uuid.into(),
        profile: SlotProfile {
            email: format!("{uuid}@example.com"),
            display_name: None,
            organization: None,
            plan: None,
            auth_kind: AgentAuthKind::Oauth,
        },
        credentials: serde_json::json!({
            "claudeAiOauth": { "accessToken": access, "refreshToken": refresh, "expiresAt": now_ms() + 60_000 },
        }),
        claude_config: Some(serde_json::json!({ "oauthAccount": {
            "accountUuid": uuid, "emailAddress": format!("{uuid}@example.com"),
        } })),
        saved_at: now_ms(),
        created_at: None,
        store_key: None,
        source_fingerprint: None,
        credentials_verified: false,
    }
}

fn refresh_of(accounts: &AgentAccounts, uuid: &str) -> Option<String> {
    accounts
        .read_slot(
            HarnessId::ClaudeCode,
            &slot_id_for(HarnessId::ClaudeCode, uuid),
        )
        .and_then(|slot| refresh_token(&slot.credentials))
}

async fn live_key(accounts: &AgentAccounts) -> Option<String> {
    accounts.live_account_key(HarnessId::ClaudeCode, None).await
}

#[tokio::test]
async fn a_chats_cli_stamping_its_account_under_an_unchanged_login_switches_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let accounts = accounts(tmp.path());
    let b = claude_slot("b", "at-b", "rt-b");
    accounts.write_slot(&b).unwrap();
    accounts.ensure_login_dir(&b).unwrap();
    sign_in(tmp.path(), "a", "at-a", "rt-a");
    accounts.list(false).await.unwrap();
    assert_eq!(refresh_of(&accounts, "a").as_deref(), Some("rt-a"));

    // A chat on account b: its CLI writes b's identity, the secret stays a's.
    write_identity(tmp.path(), "b");
    accounts.list(false).await.unwrap();
    accounts.list(false).await.unwrap();

    // b keeps its own login and its folder (chats run on it); a is still live.
    assert_eq!(refresh_of(&accounts, "b").as_deref(), Some("rt-b"));
    assert!(accounts.login_dir(&b.id).exists());
    assert_eq!(live_key(&accounts).await.as_deref(), Some("a"));
}

#[tokio::test]
async fn a_real_sign_in_changes_the_tokens_with_the_identity_and_is_taken_as_one() {
    let tmp = tempfile::tempdir().unwrap();
    let accounts = accounts(tmp.path());
    sign_in(tmp.path(), "a", "at-a", "rt-a");
    accounts.list(false).await.unwrap();
    accounts
        .write_slot(&claude_slot("b", "at-b", "rt-b"))
        .unwrap();

    sign_in(tmp.path(), "b", "at-b2", "rt-b2");
    accounts.list(false).await.unwrap();

    assert_eq!(refresh_of(&accounts, "b").as_deref(), Some("rt-b2"));
    assert_eq!(refresh_of(&accounts, "a").as_deref(), Some("rt-a"));
    assert_eq!(live_key(&accounts).await.as_deref(), Some("b"));
}

#[tokio::test]
async fn after_a_restart_a_login_saved_under_one_account_is_that_accounts_whatever_the_file_says() {
    let tmp = tempfile::tempdir().unwrap();
    let before = accounts(tmp.path());
    before
        .write_slot(&claude_slot("a", "at-a", "rt-a"))
        .unwrap();
    // The engine starts to a file that already names another account.
    sign_in(tmp.path(), "b", "at-a", "rt-a");
    let restarted = accounts(tmp.path());
    restarted.list(false).await.unwrap();

    assert!(
        restarted
            .read_slot(
                HarnessId::ClaudeCode,
                &slot_id_for(HarnessId::ClaudeCode, "b")
            )
            .is_none(),
        "the login was saved under the account that merely stamped the file"
    );
    assert_eq!(live_key(&restarted).await.as_deref(), Some("a"));
}

#[tokio::test]
async fn a_login_two_saved_accounts_hold_is_saved_into_neither_and_is_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let accounts = accounts(tmp.path());
    // Already overwritten: a and b hold one login (an old incident).
    accounts
        .write_slot(&claude_slot("a", "at-x", "rt-x"))
        .unwrap();
    accounts
        .write_slot(&claude_slot("b", "at-x", "rt-x"))
        .unwrap();
    // The live login is that same one, refreshed: a newer pair for it can't
    // say which of the two it belongs to, so it goes to neither.
    sign_in(tmp.path(), "a", "at-x", "rt-x");
    let snapshot = accounts.list(false).await.unwrap();

    let warning = snapshot
        .warnings
        .iter()
        .find(|w| w.message.contains("hold the same login"))
        .expect("the shared login is reported");
    assert!(warning.message.contains("a@example.com") && warning.message.contains("b@example.com"));

    // And a live login that another account holds is never put into this one.
    let c = accounts.claude_live_may_be_saved(
        &slot_id_for(HarnessId::ClaudeCode, "c"),
        &claude_slot("c", "at-x", "rt-x").credentials,
    );
    assert!(!c);
    assert!(accounts.claude_live_may_be_saved(
        &slot_id_for(HarnessId::ClaudeCode, "c"),
        &claude_slot("c", "at-c", "rt-c").credentials,
    ));
}

#[tokio::test]
async fn the_live_logins_folder_goes_at_once_when_the_live_token_is_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let accounts = accounts(tmp.path());
    let b = claude_slot("b", "at-b", "rt-b");
    accounts.write_slot(&b).unwrap();
    accounts.ensure_login_dir(&b).unwrap();
    // b becomes live holding the very token its folder holds.
    sign_in(tmp.path(), "b", "at-b", "rt-b");
    accounts.list(false).await.unwrap();
    assert!(!accounts.login_dir(&b.id).exists());
}

#[tokio::test]
async fn a_new_login_for_a_saved_account_goes_into_its_slot_and_its_folder_goes() {
    let tmp = tempfile::tempdir().unwrap();
    // The token's owner confirms it: a new login under a saved account's name
    // at the first look could otherwise be a stamp (see the restart case).
    let url = profile_server("b").await;
    let accounts = accounts_with_profile(tmp.path(), &url);
    let b = claude_slot("b", "at-b", "rt-b");
    accounts.write_slot(&b).unwrap();
    accounts.ensure_login_dir(&b).unwrap();
    // A terminal signs in as b: a new login (new tokens) for the account.
    sign_in(tmp.path(), "b", "at-b-new", "rt-b-new");
    accounts.list(false).await.unwrap();
    assert_eq!(refresh_of(&accounts, "b").as_deref(), Some("rt-b-new"));
    assert!(!accounts.login_dir(&b.id).exists());
}

/// Anthropic's profile endpoint, answering that every token is `uuid`'s.
async fn profile_server(uuid: &'static str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let url = format!("http://{}/profile", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = vec![0u8; 8192];
            let _ = socket.read(&mut request).await;
            let body = format!(
                r#"{{"account":{{"uuid":"{uuid}","email_address":"{uuid}@example.com"}}}}"#
            );
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    url
}

/// The 05:03 incident: account a is live, a chat on b has stamped b into the
/// identity file, and then a's own CLI refreshes a's token. The new pair
/// matches nothing seen before, but the stamp must still not win: b keeps
/// its login and its folder, and a's new login goes into a's slot.
async fn a_refresh_under_a_stamp(accounts: &AgentAccounts, root: &Path, owner_checked: bool) {
    let b = claude_slot("b", "at-b", "rt-b");
    accounts.write_slot(&b).unwrap();
    accounts.ensure_login_dir(&b).unwrap();
    sign_in(root, "a", "at-a", "rt-a");
    accounts.list(false).await.unwrap();

    // A chat on b stamps b's identity over a's unchanged login.
    write_identity(root, "b");
    accounts.list(false).await.unwrap();

    // a's CLI refreshes the live login: new tokens, the stamp untouched.
    write_secret(root, "at-a2", "rt-a2");
    forget_read(accounts);
    accounts.list(false).await.unwrap();
    accounts.list(false).await.unwrap();
    accounts.list(false).await.unwrap();

    assert_eq!(
        refresh_of(accounts, "b").as_deref(),
        Some("rt-b"),
        "b's own login is kept"
    );
    assert!(
        accounts.login_dir(&b.id).exists(),
        "b's folder is never retired on a stamp"
    );
    assert_eq!(live_key(accounts).await.as_deref(), Some("a"));
    // Confirmed by the token's owner, a's new login goes into a's slot; only
    // guessed, a's slot keeps what it holds rather than be overwritten.
    let expected = if owner_checked { "rt-a2" } else { "rt-a" };
    assert_eq!(refresh_of(accounts, "a").as_deref(), Some(expected));
}

#[tokio::test]
async fn the_live_logins_own_refresh_under_another_accounts_stamp_stays_its_own() {
    // The token's owner can't be checked: the stamp, seen before the
    // refresh, still says nothing new.
    let tmp = tempfile::tempdir().unwrap();
    a_refresh_under_a_stamp(&accounts(tmp.path()), tmp.path(), false).await;
}

#[tokio::test]
async fn the_live_logins_own_refresh_under_a_stamp_is_settled_by_the_tokens_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let url = profile_server("a").await;
    a_refresh_under_a_stamp(&accounts_with_profile(tmp.path(), &url), tmp.path(), true).await;
}

#[tokio::test]
async fn a_sign_in_under_a_stamp_of_that_same_account_is_taken_when_the_owner_says_so() {
    // The person really signs in as b while b's stamp was already there:
    // the profile endpoint names b, so b is live and gets the new login.
    let tmp = tempfile::tempdir().unwrap();
    let url = profile_server("b").await;
    let accounts = accounts_with_profile(tmp.path(), &url);
    accounts
        .write_slot(&claude_slot("b", "at-b", "rt-b"))
        .unwrap();
    sign_in(tmp.path(), "a", "at-a", "rt-a");
    accounts.list(false).await.unwrap();
    write_identity(tmp.path(), "b");
    accounts.list(false).await.unwrap();
    write_secret(tmp.path(), "at-b2", "rt-b2");
    forget_read(&accounts);
    accounts.list(false).await.unwrap();
    assert_eq!(live_key(&accounts).await.as_deref(), Some("b"));
    assert_eq!(refresh_of(&accounts, "b").as_deref(), Some("rt-b2"));
    assert_eq!(refresh_of(&accounts, "a").as_deref(), Some("rt-a"));
}

/// Threadripper at 05:13: the engine restarts (no earlier look) to the live
/// login of account c (its own CLI refreshed it, so c's slot holds an older
/// pair) under a stamp of account d, a saved account whose chats ran on its
/// folder. Taking the stamp would retire d's folder and overwrite d's slot
/// with c's login, losing d's only copy.
async fn a_restart_under_a_stamp(accounts: &AgentAccounts, root: &Path) {
    accounts
        .write_slot(&claude_slot("c", "at-c", "rt-c"))
        .unwrap();
    let d = claude_slot("d", "at-d", "rt-d");
    accounts.write_slot(&d).unwrap();
    accounts.ensure_login_dir(&d).unwrap();
    // c's login under d's stamp: the secret names nobody.
    write_identity(root, "d");
    write_secret(root, "at-c2", "rt-c2");
    for _ in 0..3 {
        accounts.list(false).await.unwrap();
    }
    assert_eq!(
        refresh_of(accounts, "d").as_deref(),
        Some("rt-d"),
        "d's own login is kept"
    );
    assert!(
        accounts.login_dir(&d.id).exists(),
        "d's folder is never retired on a stamp"
    );
}

#[tokio::test]
async fn after_a_restart_a_stamp_never_costs_the_stamped_account_its_login() {
    let tmp = tempfile::tempdir().unwrap();
    let accounts = accounts(tmp.path());
    a_restart_under_a_stamp(&accounts, tmp.path()).await;
    // The owner couldn't be checked: c's slot isn't touched either.
    assert_eq!(refresh_of(&accounts, "c").as_deref(), Some("rt-c"));
}

#[tokio::test]
async fn after_a_restart_the_tokens_owner_takes_its_new_login() {
    let tmp = tempfile::tempdir().unwrap();
    let url = profile_server("c").await;
    let accounts = accounts_with_profile(tmp.path(), &url);
    a_restart_under_a_stamp(&accounts, tmp.path()).await;
    assert_eq!(live_key(&accounts).await.as_deref(), Some("c"));
    assert_eq!(refresh_of(&accounts, "c").as_deref(), Some("rt-c2"));
}
