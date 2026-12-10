//! Resume at reset: a turn a usage limit stopped is continued by itself when
//! the limit resets.
//!
//! Some providers bank resets an account can spend (Codex); Claude has none to
//! claim, only the time each window resets. So when a limit reply stops a
//! turn and no account has room (rotation, when it is on, found none), the
//! engine schedules the stopped turn for the earliest reset it knows of and
//! relaunches it then, once, resumed. Anything the person does in the chat
//! meanwhile (a message, a Stop) or a cancel from the limit card takes it
//! back. Pending resumes are kept in a file, so a restart re-arms them.
//!
//! Only a quota is waited out: a spend cap, an admin's setting or an
//! upgrade prompt doesn't reset by itself, so those turns are left as they
//! ended (see [`resumable`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use zeron_proto::{HarnessId, RunRequest};

/// A resume runs this long after the reset it waits for: the provider's own
/// window may roll over a little after the time it named.
pub(crate) const RESUME_MARGIN_MS: i64 = if cfg!(test) { 0 } else { 60_000 };

/// What a resumed turn is told when it carries on (its first prompt is kept
/// when the stopped turn had said nothing yet).
pub(crate) const LIMIT_RESUME_PROMPT: &str =
    "Your usage limit has reset. Carry on with what you were doing.";

/// One chat's stopped turn, waiting for a reset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingResume {
    pub harness: HarnessId,
    /// When to relaunch it (epoch ms, the margin included).
    pub at_ms: i64,
    /// The user entry the stopped turn answers.
    pub message_id: String,
    /// The run to start again.
    pub request: RunRequest,
    /// The limit reply that stopped it, for the log.
    pub reason: String,
}

/// The pending resumes, by chat, and the file they are kept in.
pub(crate) struct LimitResumes {
    file: Option<PathBuf>,
    pending: Mutex<HashMap<String, PendingResume>>,
}

impl LimitResumes {
    /// The resumes kept in `file` (none when it is missing or unreadable).
    pub(crate) fn load(file: PathBuf) -> Self {
        let pending = std::fs::read_to_string(&file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        Self {
            file: Some(file),
            pending: Mutex::new(pending),
        }
    }

    /// Resumes kept in memory only (tests).
    #[cfg(test)]
    pub(crate) fn in_memory() -> Self {
        Self {
            file: None,
            pending: Mutex::new(HashMap::new()),
        }
    }

    fn persist(&self, pending: &HashMap<String, PendingResume>) {
        let Some(file) = &self.file else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec_pretty(pending) else {
            return;
        };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let staged = file.with_extension("json.tmp");
        if std::fs::write(&staged, bytes).is_ok() {
            let _ = std::fs::rename(&staged, file);
        }
    }

    /// Schedules `chat`'s stopped turn (one per chat: a later stop replaces
    /// an earlier one).
    pub(crate) fn schedule(&self, chat: &str, resume: PendingResume) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.insert(chat.to_owned(), resume);
        self.persist(&pending);
    }

    /// Takes back `chat`'s resume, if it has one.
    pub(crate) fn cancel(&self, chat: &str) -> Option<PendingResume> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let taken = pending.remove(chat);
        if taken.is_some() {
            self.persist(&pending);
        }
        taken
    }

    /// `chat`'s pending resume.
    pub(crate) fn get(&self, chat: &str) -> Option<PendingResume> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(chat)
            .cloned()
    }

    /// Every pending resume (to arm their timers at start).
    pub(crate) fn all(&self) -> Vec<(String, PendingResume)> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(chat, r)| (chat.clone(), r.clone()))
            .collect()
    }

    /// Takes `chat`'s resume when its time has come and it is still the one
    /// scheduled for `at_ms` (a newer stop or a cancel replaced or removed
    /// it: its own timer handles it).
    pub(crate) fn take_due(&self, chat: &str, at_ms: i64, now_ms: i64) -> Option<PendingResume> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending
            .get(chat)
            .is_some_and(|r| r.at_ms == at_ms && r.at_ms <= now_ms)
        {
            let taken = pending.remove(chat);
            self.persist(&pending);
            return taken;
        }
        None
    }
}

/// Whether a limit reply is a quota that resets by itself (a 5-hour, weekly
/// or model limit), not a cap only a person can lift: a spend limit, usage
/// credits run out, an admin's setting or an upgrade.
pub(crate) fn resumable(message: &str) -> bool {
    use zeron_proto::run_errors::{ProviderProblem, provider_problem};
    if provider_problem(message) != Some(ProviderProblem::LimitReached) {
        return false;
    }
    let text = message.to_ascii_lowercase();
    const NOT_A_QUOTA: &[&str] = &[
        "spend limit",
        "spending limit",
        "usage credits",
        "extra usage",
        "admin",
        "add funds",
        "upgrade",
        "seat type",
        "per minute",
        "per-minute",
    ];
    !NOT_A_QUOTA.iter().any(|needle| text.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> RunRequest {
        serde_json::from_str(
            r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#,
        )
        .unwrap()
    }

    fn resume(at_ms: i64) -> PendingResume {
        PendingResume {
            harness: HarnessId::ClaudeCode,
            at_ms,
            message_id: "m1".into(),
            request: request(),
            reason: "You've hit your 5-hour limit · resets 5am (UTC)".into(),
        }
    }

    #[test]
    fn only_a_quota_that_resets_by_itself_is_waited_out() {
        assert!(resumable("You've hit your 5-hour limit · resets 5am (UTC)"));
        assert!(resumable("Claude weekly limit reached — the turn was blocked. It resets Dec 8, 11:00pm (UTC)."));
        assert!(resumable("You've hit your Fable limit · resets Dec 5, 8am (UTC)"));
        assert!(!resumable("You've hit your channel's monthly spend limit."));
        assert!(!resumable("You're out of usage credits. Run /usage-credits to keep using Claude."));
        assert!(!resumable("Your org is out of usage — contact your admin"));
        assert!(!resumable("Harness exited with status 1"));
        assert!(!resumable("Not logged in · Please run /login"));
    }

    #[test]
    fn a_resume_is_kept_across_a_restart_and_taken_once_when_due() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("limit-resumes.json");
        let resumes = LimitResumes::load(file.clone());
        resumes.schedule("c1", resume(1_000));
        let reloaded = LimitResumes::load(file);
        assert_eq!(reloaded.get("c1"), Some(resume(1_000)));
        assert_eq!(reloaded.all().len(), 1);
        // Not yet due, or a different (replaced) schedule: left alone.
        assert_eq!(reloaded.take_due("c1", 1_000, 999), None);
        assert_eq!(reloaded.take_due("c1", 2_000, 5_000), None);
        assert_eq!(reloaded.take_due("c1", 1_000, 1_000), Some(resume(1_000)));
        assert_eq!(reloaded.take_due("c1", 1_000, 1_000), None, "once");
    }

    #[test]
    fn a_cancel_takes_it_back() {
        let resumes = LimitResumes::in_memory();
        resumes.schedule("c1", resume(1_000));
        assert!(resumes.cancel("c1").is_some());
        assert_eq!(resumes.get("c1"), None);
        assert!(resumes.cancel("c1").is_none());
    }
}
