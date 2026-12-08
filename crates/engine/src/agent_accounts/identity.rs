//! Whose login `~/.claude/.credentials.json` holds, when `~/.claude.json`
//! can't be trusted to say.
//!
//! The live Claude login is two files read together: the identity
//! (`~/.claude.json` → `oauthAccount`) and the secret
//! (`~/.claude/.credentials.json`). Nothing ties the two. The Claude CLI
//! rewrites `oauthAccount` from a profile call made with *its own* token
//! whenever its stored profile is stale, and every chat on a saved account
//! (see [`super::logins`]) is a CLI holding a token other than the live one.
//! So a chat on account B stamps B into the shared file while the secret
//! beside it is still the live account A's.
//!
//! Read naively that is a login switch to B: A's token is saved into B's slot
//! (B's own refresh token, single-use and unrecoverable, is gone), B's login
//! folder is removed as "the live login" out from under the chats running on
//! it, and the next list does it again for C.
//!
//! What tells the two cases apart is the secret. A real sign-in (a terminal
//! `claude /login`, a switch) changes the tokens along with the identity; a
//! foreign write changes the identity under tokens that did not change. So:
//!
//! - an identity that changes while the token pair is the same as at the last
//!   look is a foreign write: the identity seen before stands;
//! - a token pair first seen that a saved account already holds (and only
//!   one does) belongs to that account, whatever the file says;
//! - a token pair held by more than one saved account (already overwritten)
//!   is saved into none of them, and the accounts are reported;
//! - the live login's folder goes only when the live token is that
//!   account's: the folder's own token, or a newer one seen twice running.

use std::collections::HashMap;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeron_proto::{AgentAccountWarning, HarnessId};

use super::logins::{expires_at, oauth, refresh_token};
use super::{AgentAccounts, Slot, lock, slot_id_for, str_field};

/// What the last look at the live Claude login found.
#[derive(Default)]
pub(super) struct LiveClaude {
    seen: Option<Seen>,
}

struct Seen {
    /// Of the token pair (never the tokens themselves).
    fingerprint: String,
    /// Who the live login was taken to be.
    key: Option<String>,
    oauth: Value,
    refresh: String,
    expires: Option<i64>,
    /// The same pair and the same account as the look before this one.
    stable: bool,
    /// What the identity file claimed at this look.
    claimed: Option<String>,
    /// `key` stands on more than a guess (see [`AgentAccounts::settle_claude_identity`]):
    /// a folder is retired only on a confirmed account.
    confirmed: bool,
}

/// The parts of the last look that settling the next one needs.
struct Last {
    same_pair: bool,
    key: Option<String>,
    oauth: Value,
    claimed: Option<String>,
    confirmed: bool,
}

fn token_pair(credentials: &Value) -> Option<(String, String)> {
    let o = oauth(credentials)?;
    let refresh = str_field(o, "refreshToken").filter(|t| !t.is_empty())?;
    let access = str_field(o, "accessToken").filter(|t| !t.is_empty())?;
    Some((refresh, access))
}

fn fingerprint(refresh: &str, access: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(refresh.as_bytes());
    hash.update([0]);
    hash.update(access.as_bytes());
    format!("{:x}", hash.finalize())
}

/// The account key `detect_claude` derives from an `oauthAccount`.
fn identity_key(oauth: &Value) -> Option<String> {
    str_field(oauth, "accountUuid").or_else(|| str_field(oauth, "emailAddress"))
}

/// The `oauthAccount` a saved account stands for.
fn slot_identity(slot: &Slot) -> Value {
    slot.claude_config
        .as_ref()
        .and_then(|c| c.get("oauthAccount"))
        .cloned()
        .unwrap_or_else(
            || json!({ "accountUuid": slot.account_key, "emailAddress": slot.profile.email }),
        )
}

impl AgentAccounts {
    /// The saved Claude accounts (but `except`) whose login holds `refresh`.
    pub(super) fn claude_slots_holding(&self, refresh: &str, except: &str) -> Vec<Slot> {
        self.read_slots(HarnessId::ClaudeCode)
            .into_iter()
            .filter(|s| s.id != except && refresh_token(&s.credentials).as_deref() == Some(refresh))
            .collect()
    }

    /// The identity to take the live Claude login for: what `oauthAccount`
    /// says, unless the secret says otherwise (see the module docs).
    /// `credentials` is `None` when the secret couldn't be read: nothing to
    /// pair the identity with, so it stands and nothing is remembered.
    pub(super) async fn settle_claude_identity(
        &self,
        oauth_account: Value,
        credentials: Option<&Value>,
        claim_verified: bool,
    ) -> Value {
        let Some((refresh, access)) = credentials.and_then(token_pair) else {
            return oauth_account;
        };
        let print = fingerprint(&refresh, &access);
        let claimed = identity_key(&oauth_account);
        let claim = oauth_account.clone();
        let mut chosen = oauth_account;
        // The claim stands on more than the file's word only when the engine's
        // ownership check took the pair for the claimed account.
        let mut confirmed = claim_verified;
        // What the last look found, read out so no lock is held over the
        // profile call below.
        let last = {
            let live = lock(&self.inner.claude_live);
            live.seen.as_ref().map(|s| Last {
                same_pair: s.fingerprint == print,
                key: s.key.clone(),
                oauth: s.oauth.clone(),
                claimed: s.claimed.clone(),
                confirmed: s.confirmed,
            })
        };
        let previous = last.as_ref().filter(|l| l.same_pair);
        if let Some(previous) = previous {
            confirmed = previous.confirmed;
            if previous.key != claimed {
                tracing::warn!(was = ?previous.key, claimed = ?claimed,
                    "the Claude identity changed under an unchanged login: a chat's CLI wrote it, not a sign-in; keeping the account the login was seen as");
                chosen = previous.oauth.clone();
            }
            // A guess from an earlier look is checked again until the token's
            // owner answers.
            if !confirmed && let Some((owner, email)) = self.token_owner_of(credentials, &access).await {
                if Some(&owner) == claimed.as_ref() {
                    chosen = claim.clone();
                    confirmed = true;
                } else if Some(&owner) == previous.key.as_ref() {
                    confirmed = true;
                } else if self.is_saved_account(&owner) {
                    chosen = self.identity_for(&owner, &email);
                    confirmed = true;
                }
                // (An owner that is no saved account settles nothing: asked
                // again at the next look.)
            }
        } else if let [owner] = self.claude_slots_holding(&refresh, "").as_slice()
            && Some(&owner.account_key) != claimed.as_ref()
        {
            tracing::warn!(claimed = ?claimed, owner = %owner.id,
                "the live Claude login belongs to another saved account than the identity file names; taking it for its owner");
            chosen = slot_identity(owner);
            confirmed = true;
        } else if last.is_none()
            && self.claimed_slot_holds_another_login(claimed.as_deref(), &refresh)
        {
            // The first look since the engine started, at a new pair, while the
            // file names a saved account holding another login: a stamp left
            // by a chat on that account reads exactly like a sign-in to it.
            // Only the token's owner can say; with no answer the claim stands
            // unconfirmed, so it neither retires a folder nor overwrites a slot.
            match self.token_owner_of(credentials, &access).await {
                Some((owner, _)) if Some(&owner) == claimed.as_ref() => {}
                Some((owner, email)) if self.is_saved_account(&owner) => {
                    tracing::warn!(claimed = ?claimed, %owner,
                        "the live Claude login belongs to another account than the identity file names; taking it for its owner");
                    chosen = self.identity_for(&owner, &email);
                }
                _ => {
                    tracing::warn!(claimed = ?claimed,
                        "a new live Claude login under a saved account's name, and its owner couldn't be checked or isn't saved; not trusting the name yet");
                    confirmed = false;
                }
            }
        } else if let Some(last) = last.as_ref()
            && last.key.is_some()
            && last.key != claimed
        {
            // A new pair under a claim that isn't the account the login was
            // seen as: a real sign-in to the claimed account, or the live
            // account's own CLI refreshing its token while a chat's stamp of
            // another account sits in the identity file. The token's owner
            // tells them apart; the stamp alone never does.
            match self.token_owner_of(credentials, &access).await {
                Some((owner, _)) if Some(&owner) == claimed.as_ref() => {}
                Some((owner, _)) if Some(&owner) == last.key.as_ref() => {
                    tracing::warn!(was = ?last.key, claimed = ?claimed,
                        "the live Claude login was refreshed under another account's stamp; its token is still the account it was seen as");
                    chosen = last.oauth.clone();
                }
                Some((owner, email)) if self.is_saved_account(&owner) => {
                    tracing::warn!(claimed = ?claimed, %owner,
                        "the live Claude login belongs to another account than the identity file names; taking it for its owner");
                    chosen = self.identity_for(&owner, &email);
                }
                // An owner that is no saved account is no switch to take on a
                // stamp's say-so alone: the claim (or the account it was seen
                // as) stands, unconfirmed, until the files agree.
                Some(_) if last.claimed == claimed => {
                    chosen = last.oauth.clone();
                    confirmed = false;
                }
                Some(_) => confirmed = false,
                // No answer: a claim that was already a known stamp before the
                // tokens changed says nothing new. Keep the account, but as
                // unconfirmed: nothing is retired on its strength.
                None if last.claimed == claimed => {
                    tracing::warn!(was = ?last.key, claimed = ?claimed,
                        "the live Claude login changed under a stamp seen before, and its owner couldn't be checked; keeping the account it was seen as");
                    chosen = last.oauth.clone();
                    confirmed = false;
                }
                None => {}
            }
        }
        let key = identity_key(&chosen);
        let stable = previous.is_some_and(|p| p.key == key);
        lock(&self.inner.claude_live).seen = Some(Seen {
            fingerprint: print,
            key,
            oauth: chosen.clone(),
            refresh,
            expires: credentials.and_then(expires_at),
            stable,
            claimed,
            confirmed,
        });
        chosen
    }

    /// Whether the saved account the identity file names holds a login other
    /// than `refresh` (so taking the live login for it would overwrite one).
    fn claimed_slot_holds_another_login(&self, claimed: Option<&str>, refresh: &str) -> bool {
        let Some(claimed) = claimed else {
            return false;
        };
        self.read_slots(HarnessId::ClaudeCode)
            .iter()
            .find(|s| s.account_key == claimed)
            .and_then(|s| refresh_token(&s.credentials))
            .is_some_and(|held| held != refresh)
    }

    /// Who the live secret belongs to: what the secret itself names when it
    /// does, else Anthropic's profile endpoint says (`claude_token_owner`).
    async fn token_owner_of(
        &self,
        credentials: Option<&Value>,
        access: &str,
    ) -> Option<(String, String)> {
        let named = credentials.and_then(|c| c.get("claudeAiOauth")).and_then(|oauth| {
            let uuid = str_field(oauth, "accountUuid").or_else(|| str_field(oauth, "account_uuid"));
            let email = str_field(oauth, "emailAddress").or_else(|| str_field(oauth, "email"));
            uuid.or_else(|| email.clone()).map(|uuid| (uuid, email.unwrap_or_default()))
        });
        match named {
            Some(owner) => Some(owner),
            None => self.claude_token_owner(access).await,
        }
    }

    /// Whether `key` is one of the saved Claude accounts.
    fn is_saved_account(&self, key: &str) -> bool {
        self.read_slots(HarnessId::ClaudeCode)
            .iter()
            .any(|s| s.account_key == key)
    }

    /// The identity of account `owner`: its saved slot's, or a bare one.
    fn identity_for(&self, owner: &str, email: &str) -> Value {
        self.read_slots(HarnessId::ClaudeCode)
            .iter()
            .find(|s| s.account_key == owner)
            .map(slot_identity)
            .unwrap_or_else(|| json!({ "accountUuid": owner, "emailAddress": email }))
    }

    /// Who a Claude access token belongs to, from Anthropic's profile
    /// endpoint: `(account uuid, email)`. `None`: no answer.
    pub(super) async fn claude_token_owner(&self, access: &str) -> Option<(String, String)> {
        // One lookup per token, shared with the ownership check (agent_accounts'
        // `identities`): asking twice would only spend the profile endpoint.
        let print = format!(
            "claude-code:{}",
            crate::repos::hex(&Sha256::digest(access.as_bytes()))
        );
        let cached = lock(&self.inner.identities).get(&print).cloned();
        let known = match cached {
            Some(super::IdentityLookup::Known(key, profile, org)) => Some((key, profile, org)),
            Some(super::IdentityLookup::Failed(at)) if at.elapsed() < super::IDENTITY_RETRY => {
                return None;
            }
            _ => {
                let known = self.anthropic_identity_with_org("claude-code", access).await;
                let lookup = match &known {
                    Some((key, profile, org)) => {
                        super::IdentityLookup::Known(key.clone(), profile.clone(), org.clone())
                    }
                    None => super::IdentityLookup::Failed(std::time::Instant::now()),
                };
                lock(&self.inner.identities).insert(print, lookup);
                known
            }
        };
        let (key, profile, _) = known?;
        let uuid = key.strip_prefix("claude-code:").unwrap_or(&key).to_owned();
        Some((uuid, profile.email))
    }

    /// The account key of the live Claude login, given the identity file's
    /// claim (`claimed`) and the secret read beside it: the account the last
    /// look took this very login for, when there was one; else the claim.
    /// Read-only: decisions that must not misjudge who is live (a removal, a
    /// refresh that would spend the live refresh token) use it.
    pub(super) fn live_claude_key_for(
        &self,
        credentials: &Value,
        claimed: Option<String>,
    ) -> Option<String> {
        let Some((refresh, access)) = token_pair(credentials) else {
            return claimed;
        };
        let print = fingerprint(&refresh, &access);
        let live = lock(&self.inner.claude_live);
        match live.seen.as_ref() {
            Some(seen) if seen.fingerprint == print => seen.key.clone().or(claimed),
            _ => claimed,
        }
    }

    /// Whether the live Claude login may be saved into `slot_id`: not while
    /// another saved account already holds that very login.
    pub(super) fn claude_live_may_be_saved(&self, slot_id: &str, credentials: &Value) -> bool {
        let Some(refresh) = refresh_token(credentials) else {
            return true;
        };
        // A login only guessed to be this account's never replaces the one
        // its slot holds: that one may be the account's only copy.
        let guessed = lock(&self.inner.claude_live)
            .seen
            .as_ref()
            .is_some_and(|s| !s.confirmed && s.refresh == refresh);
        if guessed
            && self
                .read_slot(HarnessId::ClaudeCode, slot_id)
                .and_then(|s| refresh_token(&s.credentials))
                .is_some_and(|held| held != refresh)
        {
            tracing::warn!(slot = %slot_id,
                "the live Claude login isn't confirmed to be this account's; keeping the login its slot holds");
            return false;
        }
        let holders = self.claude_slots_holding(&refresh, slot_id);
        if holders.is_empty() {
            return true;
        }
        let ids: Vec<&str> = holders.iter().map(|s| s.id.as_str()).collect();
        tracing::warn!(slot = %slot_id, held_by = ?ids,
            "the live Claude login is already held by another saved account; not saving it here");
        false
    }

    /// The live login's account has no folder of its own: it goes, folded
    /// back into the slot, but only when the live token really is that
    /// account's (see the module docs). Otherwise chats running on the folder
    /// keep it.
    pub(super) async fn retire_live_login_dir(&self, key: &str) {
        let slot_id = slot_id_for(HarnessId::ClaudeCode, key);
        if !self.login_dir(&slot_id).exists() {
            return;
        }
        let verdict = {
            let live = lock(&self.inner.claude_live);
            live.seen
                .as_ref()
                // Only an account the live login is confirmed to be may lose
                // its folder on a newer token alone: a guess (a stamp kept
                // when the owner couldn't be checked) never retires one.
                .map(|s| (s.refresh.clone(), s.expires, s.stable && s.confirmed))
        };
        let Some((live_refresh, live_expires, stable)) = verdict else {
            // Nothing known of the live secret: nothing to fold back.
            return;
        };
        let retire = match self.read_login(&slot_id) {
            // A wiped or unreadable folder holds nothing worth keeping.
            None => true,
            Some(folder) => {
                refresh_token(&folder).as_deref() == Some(live_refresh.as_str())
                    || (stable
                        && live_expires >= expires_at(&folder)
                        && self
                            .claude_slots_holding(&live_refresh, &slot_id)
                            .is_empty())
            }
        };
        if retire {
            self.retire_login_dir(&slot_id, true, "is the live login")
                .await;
        } else {
            tracing::debug!(slot = %slot_id,
                "keeping a Claude login folder: the live login isn't (yet) known to be this account's");
        }
    }

    /// Saved Claude accounts that hold one and the same login, as their
    /// emails: all but one of them were overwritten with it.
    pub(super) fn duplicate_claude_logins(&self) -> Vec<Vec<String>> {
        let mut by_login: HashMap<String, Vec<String>> = HashMap::new();
        for slot in self.read_slots(HarnessId::ClaudeCode) {
            if let Some(refresh) = refresh_token(&slot.credentials) {
                by_login
                    .entry(refresh)
                    .or_default()
                    .push(slot.profile.email);
            }
        }
        let mut groups: Vec<Vec<String>> = by_login
            .into_values()
            .filter(|emails| emails.len() > 1)
            .collect();
        for group in &mut groups {
            group.sort();
        }
        groups.sort();
        groups
    }

    /// One warning per set of saved Claude accounts holding the same login.
    pub(super) fn duplicate_login_warnings(&self) -> Vec<AgentAccountWarning> {
        self.duplicate_claude_logins()
            .into_iter()
            .map(|emails| AgentAccountWarning {
                harness: HarnessId::ClaudeCode,
                message: format!(
                    "These saved Claude accounts hold the same login: {}. All but one lost \
                     their own — sign each of the others in again.",
                    emails.join(", ")
                ),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
