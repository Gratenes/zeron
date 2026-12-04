use std::time::Duration;

use chrono::{DateTime, Utc};
use zeron_proto::Schedule;

use crate::doc_host::DocHost;
use crate::schedule_repeat::next_run;
use crate::workspace_host::WorkspaceHost;

pub const DEFAULT_GRACE: Duration = Duration::from_secs(60 * 60);
const MAX_NAP: Duration = Duration::from_secs(60);
const SYNC_WAIT: Duration = Duration::from_secs(20);
const RETRY: chrono::Duration = chrono::Duration::seconds(5);

pub fn grace_from_env() -> Duration {
    std::env::var("ZERON_SCHEDULE_GRACE_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(DEFAULT_GRACE, Duration::from_secs)
}

pub fn spawn(workspace: WorkspaceHost, doc_host: DocHost, grace: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        wait_for_sync(&workspace).await;
        let mut changes = workspace.watch_schedules();
        loop {
            let next = sweep(&workspace, &doc_host, Utc::now(), grace);
            let nap = next
                .map(|at| (at - Utc::now()).to_std().unwrap_or(Duration::ZERO))
                .map_or(MAX_NAP, |wait| wait.min(MAX_NAP));
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(nap) => {}
            }
        }
    })
}

async fn wait_for_sync(workspace: &WorkspaceHost) {
    if !workspace.edge_expected() {
        return;
    }
    let deadline = tokio::time::Instant::now() + SYNC_WAIT;
    while tokio::time::Instant::now() < deadline {
        if workspace.sync_status().is_some_and(|status| status.synced) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

pub fn sweep(workspace: &WorkspaceHost, doc_host: &DocHost, now: DateTime<Utc>, grace: Duration) -> Option<DateTime<Utc>> {
    let grace = chrono::Duration::from_std(grace).unwrap_or(chrono::Duration::hours(1));
    let mut wake: Option<DateTime<Utc>> = None;
    let mut wake_at = |at: Option<DateTime<Utc>>| {
        if let Some(at) = at {
            wake = Some(wake.map_or(at, |w| w.min(at)));
        }
    };
    for schedule in workspace.read_schedules() {
        if !schedule.is_pending() || !workspace.hosts_chat_row(&schedule.chat_id) {
            continue;
        }
        if schedule.fire_at > now {
            wake_at(Some(schedule.fire_at));
            continue;
        }
        if now - schedule.fire_at > grace {
            let following = next_run(&schedule, now, false);
            match workspace.skip_schedule(&schedule.id, now, following) {
                Ok(true) => {
                    tracing::warn!(schedule = %schedule.id, chat = %schedule.chat_id, "scheduled message missed: its time passed while this engine was down");
                    wake_at(following);
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(schedule = %schedule.id, %error, "couldn't stamp a missed schedule");
                    wake_at(Some(now + RETRY));
                }
            }
            continue;
        }
        let following = next_run(&schedule, now, true);
        match workspace.fire_schedule(&schedule.id, now, following) {
            Ok(true) => {
                if let Err(error) = deliver(workspace, doc_host, &schedule) {
                    tracing::warn!(schedule = %schedule.id, chat = %schedule.chat_id, %error, "a scheduled message was taken but couldn't be queued");
                }
                wake_at(following);
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(schedule = %schedule.id, %error, "couldn't take a due schedule");
                wake_at(Some(now + RETRY));
            }
        }
    }
    wake
}

fn deliver(workspace: &WorkspaceHost, doc_host: &DocHost, schedule: &Schedule) -> Result<(), crate::EngineError> {
    let set_by = schedule.created_by.as_deref().map(|id| {
        let short: String = id.chars().take(8).collect();
        match workspace.chat(id).ok().flatten().and_then(|c| c.title) {
            Some(title) if !title.trim().is_empty() => format!("{} ({short})", title.trim()),
            _ => short,
        }
    });
    let text = zeron_proto::scheduled_message(set_by.as_deref(), schedule.fire_at, &schedule.text);
    doc_host.queue_message(&schedule.chat_id, &text, Vec::new())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::HarnessRegistry;
    use crate::schedule_repeat::{RepeatSpec, plan};
    use crate::workspace_host::NewSchedule;
    use serde_json::json;
    use std::path::Path;
    use zeron_proto::{HarnessId, Repeat, ScheduleState};
    use zeron_rpc::{RpcService, methods};

    const GRACE: Duration = Duration::from_secs(3600);
    const HOUR: i64 = 3_600_000;

    fn core_at(dir: &Path) -> crate::EngineCore {
        crate::EngineCore::assemble_with_profile(
            crate::EngineProfile::local(dir).unwrap(),
            std::sync::Arc::new(HarnessRegistry::new()),
            HarnessId::Codex,
            None,
        )
        .unwrap()
    }

    async fn chat(core: &crate::EngineCore, id: &str, device: &str) {
        core.rpc_service()
            .handle(
                methods::MUTATE,
                json!({"op":"createChat", "chatId":id, "deviceId":device,
                    "config":{"harness":"codex","sandbox":"workspace-write","access":"supervised"}}),
            )
            .await
            .unwrap();
    }

    fn at(ms: i64) -> DateTime<Utc> {
        DateTime::from_timestamp_millis(ms).unwrap()
    }

    fn queued(core: &crate::EngineCore, chat: &str) -> Vec<String> {
        core.doc_host.open(chat).unwrap().watch_queue().borrow().iter().map(|q| q.text.clone()).collect()
    }

    fn hold(core: &crate::EngineCore, chat: &str) {
        core.doc_host.open(chat).unwrap();
        core.doc_host.pause_all_queues();
    }

    fn once(core: &crate::EngineCore, chat: &str, text: &str, ms: i64, by: Option<&str>) -> Schedule {
        core.workspace
            .create_schedule(NewSchedule {
                chat_id: chat.into(),
                text: text.into(),
                fire_at: at(ms),
                created_by: by.map(str::to_owned),
                repeat: None,
                until: None,
                max_runs: None,
            })
            .unwrap()
    }

    fn repeating(core: &crate::EngineCore, chat: &str, first_ms: i64, secs: u64, until: Option<i64>, max: Option<u32>) -> Schedule {
        core.workspace
            .create_schedule(NewSchedule {
                chat_id: chat.into(),
                text: "standup".into(),
                fire_at: at(first_ms),
                created_by: None,
                repeat: Some(Repeat::Every { seconds: secs }),
                until: until.map(at),
                max_runs: max,
            })
            .unwrap()
    }

    fn row(core: &crate::EngineCore, id: &str) -> Schedule {
        core.workspace.read_schedules().into_iter().find(|s| s.id == id).unwrap()
    }

    fn sweep_at(core: &crate::EngineCore, ms: i64) -> Option<DateTime<Utc>> {
        sweep(&core.workspace, &core.doc_host, at(ms), GRACE)
    }

    #[tokio::test]
    async fn a_due_schedule_is_sent_once_with_its_header_and_never_again() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        chat(&core, "setter", &core.device_id).await;
        hold(&core, "c");
        let s = once(&core, "c", "check the deploy", 10_000, Some("setter"));
        assert_eq!(sweep_at(&core, 9_000), Some(at(10_000)));
        assert!(queued(&core, "c").is_empty());
        assert_eq!(sweep_at(&core, 10_500), None);
        let sent = queued(&core, "c");
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(
            sent[0].starts_with("[Scheduled message, set by Zeron chat setter, due 1970-01-01 00:00 UTC.]\n\n"),
            "{}",
            sent[0]
        );
        assert_eq!(zeron_proto::scheduled_message_body(&sent[0]), Some("check the deploy"));
        let r = row(&core, &s.id);
        assert_eq!((r.state(), r.fired_at, r.runs), (ScheduleState::Fired, Some(at(10_500)), 1));
        for now in [10_600, 20_000, 3_000_000] {
            sweep_at(&core, now);
        }
        assert_eq!(queued(&core, "c").len(), 1);
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_cancelled_schedule_never_fires() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        hold(&core, "c");
        let s = once(&core, "c", "nope", 10_000, None);
        assert!(core.workspace.cancel_schedule(&s.id).unwrap());
        assert!(!core.workspace.cancel_schedule(&s.id).unwrap());
        assert_eq!(sweep_at(&core, 11_000), None);
        assert!(queued(&core, "c").is_empty());
        assert_eq!(row(&core, &s.id).state(), ScheduleState::Cancelled);
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn one_found_past_its_grace_is_missed_and_one_within_it_is_sent() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        hold(&core, "c");
        let late = once(&core, "c", "too late", 1_000, None);
        let ok = once(&core, "c", "still fine", 3_000_000, None);
        sweep_at(&core, 3_700_000);
        assert_eq!(row(&core, &late.id).state(), ScheduleState::Missed);
        assert_eq!(row(&core, &ok.id).state(), ScheduleState::Fired);
        let sent = queued(&core, "c");
        assert_eq!(sent.len(), 1);
        assert_eq!(zeron_proto::scheduled_message_body(&sent[0]), Some("still fine"));
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn only_the_chats_host_fires_it() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "elsewhere", "another-device").await;
        hold(&core, "elsewhere");
        let s = once(&core, "elsewhere", "not mine to send", 1_000, None);
        assert_eq!(sweep_at(&core, 2_000), None);
        assert!(queued(&core, "elsewhere").is_empty());
        assert!(row(&core, &s.id).is_pending(), "left for its host");
        assert!(core.workspace.create_schedule(NewSchedule {
            chat_id: "ghost".into(),
            text: "x".into(),
            fire_at: at(1),
            created_by: None,
            repeat: None,
            until: None,
            max_runs: None,
        }).is_err());
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_schedule_survives_an_engine_restart_and_fires_once_across_restarts() {
        let temp = tempfile::tempdir().unwrap();
        let id = {
            let core = core_at(temp.path());
            chat(&core, "c", &core.device_id).await;
            let s = once(&core, "c", "after the restart", 10_000, None);
            core.sessions.shutdown().await;
            s.id
        };
        {
            let core = core_at(temp.path());
            assert!(row(&core, &id).is_pending(), "read back from disk");
            hold(&core, "c");
            sweep_at(&core, 12_000);
            let sent = queued(&core, "c");
            assert_eq!(sent.len(), 1, "{sent:?}");
            assert_eq!(zeron_proto::scheduled_message_body(&sent[0]), Some("after the restart"));
            core.sessions.shutdown().await;
        }
        let core = core_at(temp.path());
        assert_eq!(row(&core, &id).state(), ScheduleState::Fired, "the stamp is on disk");
        hold(&core, "c");
        sweep_at(&core, 13_000);
        let copies = queued(&core, "c").iter().filter(|t| t.contains("after the restart")).count();
        assert!(copies <= 1, "{copies} copies");
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn the_task_wakes_for_a_new_schedule_and_skips_a_cancelled_one() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        hold(&core, "c");
        let task = spawn(core.workspace.clone(), core.doc_host.clone(), GRACE);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let soon = (Utc::now() + chrono::Duration::milliseconds(300)).timestamp_millis();
        let dropped = once(&core, "c", "cancelled", soon, None);
        once(&core, "c", "kept", soon, None);
        core.workspace.cancel_schedule(&dropped.id).unwrap();
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let sent = queued(&core, "c");
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(zeron_proto::scheduled_message_body(&sent[0]), Some("kept"));
        task.abort();
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_repeating_schedule_fires_once_per_occurrence_and_moves_on() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        hold(&core, "c");
        let s = repeating(&core, "c", 10_000, 3_600, None, None);
        assert_eq!(sweep_at(&core, 10_500), Some(at(10_000 + HOUR)));
        let r = row(&core, &s.id);
        assert_eq!((r.fire_at, r.runs, r.is_pending()), (at(10_000 + HOUR), 1, true));
        for now in [10_600, 20_000, HOUR] {
            sweep_at(&core, now);
        }
        assert_eq!(queued(&core, "c").len(), 1);
        sweep_at(&core, 10_000 + HOUR + 1);
        sweep_at(&core, 10_000 + 2 * HOUR + 1);
        assert_eq!(queued(&core, "c").len(), 3);
        assert_eq!(row(&core, &s.id).runs, 3);
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn max_runs_and_until_end_it_on_its_last_run() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        hold(&core, "c");
        let by_count = repeating(&core, "c", 10_000, 3_600, None, Some(2));
        let by_time = repeating(&core, "c", 10_000, 3_600, Some(10_000 + HOUR), None);
        for k in 0..5 {
            sweep_at(&core, 10_000 + k * HOUR + 1);
        }
        let a = row(&core, &by_count.id);
        assert_eq!((a.runs, a.state()), (2, ScheduleState::Fired));
        let b = row(&core, &by_time.id);
        assert_eq!((b.runs, b.state()), (2, ScheduleState::Fired), "the fire at until is the last");
        assert_eq!(queued(&core, "c").len(), 4);
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_repeating_one_found_past_grace_skips_ahead_with_no_catch_up_burst() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        hold(&core, "c");
        let late = repeating(&core, "c", 10_000, 3_600, None, None);
        let now = 10_000 + 5 * HOUR;
        assert_eq!(sweep_at(&core, now), Some(at(10_000 + 6 * HOUR)));
        assert!(queued(&core, "c").is_empty(), "nothing sent for the hours it missed");
        let r = row(&core, &late.id);
        assert_eq!((r.runs, r.fire_at, r.state()), (0, at(10_000 + 6 * HOUR), ScheduleState::Pending));
        core.workspace.cancel_schedule(&late.id).unwrap();
        let over = repeating(&core, "c", 30_000_000, 3_600, Some(30_000_000 + HOUR), None);
        sweep_at(&core, 30_000_000 + 5 * HOUR);
        assert_eq!(row(&core, &over.id).state(), ScheduleState::Missed);
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_repeating_schedule_survives_restarts_and_never_repeats_an_occurrence() {
        let temp = tempfile::tempdir().unwrap();
        let id = {
            let core = core_at(temp.path());
            chat(&core, "c", &core.device_id).await;
            let s = repeating(&core, "c", 10_000, 3_600, None, Some(3));
            core.sessions.shutdown().await;
            s.id
        };
        for (now, runs) in [(10_500, 1), (10_600, 1), (10_000 + HOUR + 10, 2), (10_000 + 2 * HOUR + 10, 3), (10_000 + 9 * HOUR, 3)] {
            let core = core_at(temp.path());
            hold(&core, "c");
            sweep_at(&core, now);
            assert_eq!(row(&core, &id).runs, runs, "at {now}");
            core.sessions.shutdown().await;
        }
        let core = core_at(temp.path());
        assert_eq!(row(&core, &id).state(), ScheduleState::Fired, "max_runs honoured across engines");
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_cron_schedule_moves_to_its_next_occurrence_across_dst() {
        let temp = tempfile::tempdir().unwrap();
        let core = core_at(temp.path());
        chat(&core, "c", &core.device_id).await;
        hold(&core, "c");
        let spec = RepeatSpec { cron: Some("30 2 * * *".into()), timezone: Some("America/New_York".into()), ..Default::default() };
        let now = DateTime::parse_from_rfc3339("2026-03-07T12:00:00Z").unwrap().with_timezone(&Utc);
        let p = plan(Some(&spec), None, None, None, now).unwrap();
        assert_eq!(p.first.to_rfc3339(), "2026-03-08T07:00:00+00:00", "02:30 doesn't exist on the 8th");
        let s = core
            .workspace
            .create_schedule(NewSchedule {
                chat_id: "c".into(),
                text: "nightly".into(),
                fire_at: p.first,
                created_by: None,
                repeat: p.repeat,
                until: None,
                max_runs: None,
            })
            .unwrap();
        let next = sweep(&core.workspace, &core.doc_host, p.first + chrono::Duration::seconds(5), GRACE);
        assert_eq!(next.unwrap().to_rfc3339(), "2026-03-09T06:30:00+00:00");
        assert_eq!(queued(&core, "c").len(), 1);
        assert_eq!(row(&core, &s.id).fire_at.to_rfc3339(), "2026-03-09T06:30:00+00:00");
        core.sessions.shutdown().await;
    }
}
