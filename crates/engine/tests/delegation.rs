use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use zeron_doc::{MessagePart, MessageRole, SessionCommandPayload, SessionCommandStatus, SessionMessageEntry};
use zeron_engine::delegation::Timing;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::delegation::wake_notice;
use zeron_proto::{
    AccessMode, AgentEvent, ChatConfig, ChildKind, DelegatedStatus, DelegatedTaskView, DeliveryState, DoneStatus,
    HarnessId, Model, NativeTurnOutcome, ReasoningLevel, RunRequest, SandboxLevel, Session, SessionStatus,
    SteeringMode, UserInputAnswer, UserInputQuestion, WaitingKind, WakeKind, WakeNotice,
};
use zeron_rpc::methods;

#[derive(Default)]
struct Stage {
    gates: Mutex<HashMap<String, watch::Sender<bool>>>,
    prompts: Mutex<Vec<String>>,
}

impl Stage {
    fn gate(&self, name: &str) -> watch::Receiver<bool> {
        self.gates
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_insert_with(|| watch::channel(false).0)
            .subscribe()
    }

    fn open(&self, name: &str) {
        drop(self.gate(name));
        self.gates.lock().unwrap()[name].send_replace(true);
    }
}

struct Scripted {
    id: HarnessId,
    persistent: bool,
    stage: Arc<Stage>,
}

fn done(status: DoneStatus, error: Option<String>) -> AgentEvent {
    AgentEvent::Done {
        status,
        result: None,
        error,
        session_id: Some("provider-session".into()),
    }
}

async fn play(
    stage: &Stage,
    prompt: &str,
    tx: &mpsc::Sender<Result<AgentEvent, HarnessError>>,
    controls: &mut RunControls,
) -> bool {
    stage.prompts.lock().unwrap().push(prompt.to_owned());
    let mut reply = format!("ok {}", prompt.chars().take(12).collect::<String>());
    if prompt.starts_with("hold talking") {
        let _ = tx.send(Ok(AgentEvent::TextDelta { text: "started".into() })).await;
    }
    if let Some(name) = prompt.strip_prefix("hold ") {
        let mut gate = stage.gate(name);
        tokio::select! {
            () = async { drop(gate.wait_for(|open| *open).await) } => {}
            _ = controls.interrupt.cancelled() => {
                let _ = tx.send(Ok(done(DoneStatus::Interrupted, None))).await;
                return false;
            }
        }
        reply = format!("result {name}");
    }
    if prompt.starts_with("ask") || prompt.starts_with("approve") {
        let question = UserInputQuestion {
            id: "q1".into(),
            header: if prompt.starts_with("approve") { "Approve command".into() } else { "Branch".into() },
            question: "Which branch?".into(),
            options: if prompt.starts_with("approve") {
                vec!["Yes".into(), "No".into()]
            } else {
                vec!["main".into(), "next".into()]
            },
            multi_select: false,
            prefill: None,
            multiline: false,
            note: None,
        };
        let answers = (controls.request_input)(vec![question]).await.unwrap_or_default();
        reply = format!(
            "answered {}",
            answers.first().and_then(|a| a.labels.first()).cloned().unwrap_or_default()
        );
    }
    if prompt.starts_with("fail") {
        let _ = tx.send(Ok(done(DoneStatus::Errored, Some("boom".into())))).await;
        return false;
    }
    let _ = tx.send(Ok(AgentEvent::TextDelta { text: reply })).await;
    let _ = tx.send(Ok(done(DoneStatus::Completed, None))).await;
    true
}

#[async_trait]
impl Harness for Scripted {
    fn id(&self) -> HarnessId {
        self.id
    }
    fn display_name(&self) -> &str {
        "Scripted"
    }
    fn supports_steering(&self) -> bool {
        self.persistent
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let (tx, rx) = mpsc::channel(16);
        let (stage, persistent) = (self.stage.clone(), self.persistent);
        tokio::spawn(async move {
            if !play(&stage, &request.prompt, &tx, &mut controls).await || !persistent {
                return;
            }
            loop {
                tokio::select! {
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        let _ = tx
                            .send(Ok(AgentEvent::Steered { assistant_message_id: None, next_assistant_message_id: None }))
                            .await;
                        if !play(&stage, &steer.prompt, &tx, &mut controls).await {
                            return;
                        }
                    }
                    _ = controls.interrupt.cancelled() => {
                        let _ = tx.send(Ok(done(DoneStatus::Interrupted, None))).await;
                        return;
                    }
                }
            }
        });
        Ok(tokio_stream(rx))
    }
}

fn tokio_stream(
    rx: mpsc::Receiver<Result<AgentEvent, HarnessError>>,
) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) }).boxed()
}

fn fast() -> Timing {
    Timing {
        coalesce: Duration::from_millis(150),
        question_grace: Duration::from_millis(100),
        tick: Duration::from_millis(100),
        reply_local: Duration::from_secs(2),
        reply_remote: Duration::from_millis(300),
    }
}

struct Rig {
    core: EngineCore,
    stage: Arc<Stage>,
    seen: Arc<Mutex<Vec<Session>>>,
}

fn assemble(dir: &Path, stage: &Arc<Stage>, parent_persistent: bool) -> EngineCore {
    let registry = HarnessRegistry::new();
    for (id, persistent) in [
        (HarnessId::Mock, parent_persistent),
        (HarnessId::Codex, true),
        (HarnessId::Opencode, false),
    ] {
        registry.register(Arc::new(Scripted {
            id,
            persistent,
            stage: stage.clone(),
        }));
    }
    let core = EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None).unwrap();
    core.sessions.delegations().set_timing(fast());
    core.sessions.set_no_ipc_port();
    core
}

fn config(harness: HarnessId) -> ChatConfig {
    ChatConfig {
        harness,
        model: None,
        reasoning: None,
        unrecognized_reasoning: None,
        unrecognized_sandbox: None,
        model_options: Default::default(),
        sandbox: SandboxLevel::WorkspaceWrite,
        access: AccessMode::FullAccess,
        plan: false,
    }
}

fn run_request(harness: HarnessId, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.into(),
        harness: Some(harness),
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: std::env::temp_dir().display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: AccessMode::FullAccess,
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        resume: None,
        attachments: Vec::new(),
        worktree: None,
        mcp: None,
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

impl Rig {
    fn new(dir: &Path, parent_persistent: bool) -> Self {
        let stage = Arc::new(Stage::default());
        let core = assemble(dir, &stage, parent_persistent);
        core.workspace
            .create_chat(
                "parent",
                None,
                Some(&core.device_id),
                Some(config(HarnessId::Mock)),
                Some(std::env::temp_dir().display().to_string()),
            )
            .unwrap();
        Self::watch(core, stage)
    }

    fn watch(core: EngineCore, stage: Arc<Stage>) -> Self {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut rows = core.sessions.watch_sessions();
        let log = seen.clone();
        tokio::spawn(async move {
            while rows.changed().await.is_ok() {
                if let Some(row) = rows.borrow_and_update().iter().find(|s| s.chat_id == "parent") {
                    log.lock().unwrap().push(row.clone());
                }
            }
        });
        Self { core, stage, seen }
    }

    fn child(&self, id: &str, harness: HarnessId, device: &str) {
        self.core
            .workspace
            .create_chat_hosted(
                id,
                None,
                Some(device),
                None,
                Some(config(harness)),
                Some(std::env::temp_dir().display().to_string()),
                Some("parent".into()),
                Some(ChildKind::Subagent),
            )
            .unwrap();
    }

    fn send(&self, chat: &str, harness: HarnessId, prompt: &str) -> String {
        let message_id = uuid::Uuid::new_v4().to_string();
        self.core
            .doc_host
            .queue_command(
                chat,
                SessionCommandPayload::Run {
                    request: run_request(harness, prompt),
                    message_id: message_id.clone(),
                },
            )
            .unwrap();
        message_id
    }

    async fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        zeron_rpc::memory_client(self.core.rpc_service())
            .call(method, params)
            .await
            .map_err(|e| e.to_string())
    }

    async fn delegate(&self, child: &str, harness: HarnessId, prompt: &str, wake: &str) -> String {
        let message_id = uuid::Uuid::new_v4().to_string();
        let task = self
            .rpc(
                methods::REGISTER_DELEGATED_TASK,
                json!({ "chatId": "parent", "childChatId": child, "messageId": message_id, "title": child, "completionWake": wake }),
            )
            .await
            .unwrap();
        self.core
            .doc_host
            .queue_command(
                child,
                SessionCommandPayload::Run {
                    request: run_request(harness, prompt),
                    message_id,
                },
            )
            .unwrap();
        task["taskId"].as_str().unwrap().to_owned()
    }

    async fn tasks(&self) -> Vec<DelegatedTaskView> {
        serde_json::from_value(
            self.rpc(methods::LIST_DELEGATED_TASKS, json!({ "chatId": "parent" }))
                .await
                .unwrap(),
        )
        .unwrap()
    }

    fn row(&self) -> Session {
        self.core.sessions.session_status("parent").expect("the parent has a row")
    }

    fn status_of(&self, chat: &str) -> Option<SessionStatus> {
        self.core.sessions.session_status(chat).map(|s| s.status)
    }

    fn entries(&self, chat: &str) -> Vec<SessionMessageEntry> {
        self.core.doc_host.open(chat).unwrap().doc().read_entries().unwrap()
    }

    fn wakes(&self) -> Vec<(WakeNotice, String)> {
        self.entries("parent")
            .iter()
            .filter(|e| e.role == MessageRole::User)
            .filter_map(|e| match &e.parts[0] {
                MessagePart::Text { text, .. } => wake_notice(text).map(|(n, body)| (n, body.to_owned())),
                _ => None,
            })
            .collect()
    }

    async fn parent_working(&self) {
        self.send("parent", HarnessId::Mock, "hold main");
        self.started("parent", "hold main", 1).await;
    }

    async fn parent_parked(&self) {
        self.stage.open("main");
        self.until("the parent waits", |r| {
            let row = r.row();
            row.status == SessionStatus::Idle && row.waiting.is_some()
        })
        .await;
    }

    async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "never: {what}\nran: {:?}\nqueued: {:?}\ncommands: {:?}\nentries: {:?}\nparent: {:?}\ntasks: {:#?}",
                self.stage.prompts.lock().unwrap(),
                self.core.doc_host.open("parent").unwrap().doc().read_queue().unwrap(),
                self.core.doc_host.open("parent").unwrap().doc().read_commands().unwrap(),
                self.entries("parent"),
                self.core.sessions.session_status("parent"),
                self.core.sessions.delegations().of_parent("parent"),
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn finished(&self) {
        self.until("the parent finishes", |r| {
            let Some(row) = r.core.sessions.session_status("parent") else {
                return false;
            };
            row.status == SessionStatus::Idle && row.waiting.is_none() && row.last_completed_turn.is_some()
        })
        .await;
    }

    fn never_completed(&self) {
        for row in self.seen.lock().unwrap().iter() {
            assert!(row.last_completed_turn.is_none(), "a completion flickered: {row:?}");
            assert!(row.last_turn_outcome.is_none(), "an outcome flickered: {row:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fan_out_parks_the_parent_and_one_wake_brings_every_result() {
    for persistent in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), persistent);
        rig.child("a", HarnessId::Codex, &rig.core.device_id);
        rig.child("b", HarnessId::Opencode, &rig.core.device_id);
        rig.parent_working().await;
        rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
        rig.delegate("b", HarnessId::Opencode, "hold b", "always").await;
        rig.parent_parked().await;
        let row = rig.row();
        let on = &row.waiting.as_ref().unwrap().on;
        assert_eq!(on.len(), 2);
        assert!(on.iter().all(|w| w.kind == WaitingKind::SubagentChat));
        assert_eq!(on[0].child_chat_id.as_deref(), Some("a"));
        assert_eq!(on[0].device_id.as_deref(), Some(rig.core.device_id.as_str()));
        assert_eq!(on[0].harness, Some(HarnessId::Codex));
        rig.until("both run", |r| {
            r.core
                .sessions
                .delegations()
                .of_parent("parent")
                .iter()
                .all(|t| t.status == DelegatedStatus::Running)
        })
        .await;

        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(rig.row().waiting.is_some());
        rig.never_completed();
        assert!(rig.wakes().is_empty());

        rig.stage.open("a");
        rig.stage.open("b");
        rig.finished().await;
        let wakes = rig.wakes();
        assert_eq!(wakes.len(), 1, "persistent {persistent}: one wake for both");
        let (notice, body) = &wakes[0];
        assert_eq!(notice.kind, WakeKind::Results);
        assert_eq!(notice.tasks.len(), 2);
        assert_eq!(notice.open, 0);
        assert!(notice.tasks.iter().all(|t| t.status == DelegatedStatus::Completed));
        assert!(body.contains("result a") && body.contains("result b"), "{body}");
        assert!(rig.tasks().await.iter().all(|t| t.task.delivery_state == DeliveryState::Acknowledged));
        let seen = rig.seen.lock().unwrap().clone();
        let woke = seen.iter().rposition(|r| r.status == SessionStatus::Working).unwrap();
        for row in &seen[..woke] {
            assert!(row.last_completed_turn.is_none(), "{row:?}");
        }
        assert!(
            rig.core.workspace.chat("parent").unwrap().unwrap().last_message_preview.is_none_or(|p| !p.contains("delegated")),
            "a wake is no preview"
        );
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_result_wakes_the_parent_and_only_the_last_one_finishes_it() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.child("b", HarnessId::Opencode, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "fail now", "always").await;
    rig.delegate("b", HarnessId::Opencode, "hold b", "always").await;
    rig.parent_parked().await;
    rig.until("the failure is told", |r| r.wakes().len() == 1).await;
    let (notice, body) = rig.wakes().remove(0);
    assert_eq!(notice.tasks[0].status, DelegatedStatus::Failed);
    assert_eq!(notice.open, 1);
    assert!(body.contains("Still running: b"), "{body}");
    rig.until("it waits again", |r| {
        let row = r.row();
        row.status == SessionStatus::Idle && row.waiting.as_ref().is_some_and(|w| w.on.len() == 1)
    })
    .await;
    rig.never_completed();
    rig.send("parent", HarnessId::Mock, "how is it going");
    rig.until("their message is answered", |r| {
        r.stage.prompts.lock().unwrap().iter().any(|p| p == "how is it going")
            && r.status_of("parent") == Some(SessionStatus::Idle)
    })
    .await;
    assert!(rig.row().waiting.is_some());
    rig.never_completed();
    rig.stage.open("b");
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 2);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settled_only_waits_for_its_whole_cohort() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    for child in ["a", "b"] {
        rig.child(child, HarnessId::Opencode, &rig.core.device_id);
    }
    rig.parent_working().await;
    for child in ["a", "b"] {
        rig.delegate(child, HarnessId::Opencode, &format!("hold {child}"), "settledOnly").await;
    }
    rig.parent_parked().await;
    rig.stage.open("a");
    rig.until("a is in", |r| {
        r.row().waiting.as_ref().is_some_and(|w| w.on.len() == 1)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(rig.wakes().is_empty());
    rig.stage.open("b");
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    assert_eq!(rig.wakes()[0].0.tasks.len(), 2);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_everything_stops_the_children_and_disposes_their_results() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.child("far", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    rig.core
        .doc_host
        .queue_command("parent", SessionCommandPayload::Interrupt { everything: Some("stop".into()), restart_with: Vec::new() })
        .unwrap();
    rig.until("a is stopped", |r| r.status_of("a") == Some(SessionStatus::Idle)).await;
    rig.until("the parent waits no more", |r| {
        let row = r.row();
        row.waiting.is_none() && row.last_turn_outcome.is_some()
    })
    .await;
    let row = rig.row();
    assert_eq!(row.last_completed_turn, None);
    assert_eq!(row.last_turn_outcome.map(|o| o.status), Some(DoneStatus::Interrupted));
    let commands = rig.core.doc_host.open("far").unwrap().doc().read_commands().unwrap();
    assert!(commands.iter().any(|c| matches!(c.payload, SessionCommandPayload::Interrupt { .. })));
    rig.core.workspace.record_session(&remote_row("far", Some("turn-1"), SessionStatus::Idle));
    rig.stage.open("a");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(rig.wakes().is_empty());
    for task in rig.tasks().await {
        assert_eq!(task.task.status, DelegatedStatus::Cancelled);
        assert_eq!(task.task.delivery_state, DeliveryState::Disposed);
        assert_eq!(task.cohort, zeron_proto::CohortDisposition::Stopped);
    }
    rig.send("parent", HarnessId::Mock, "go on");
    rig.finished().await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quick_answer_right_after_a_stop_never_leaves_the_chat_working() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    let mut last = None;
    for i in 0..15 {
        rig.core
            .doc_host
            .queue_command("parent", SessionCommandPayload::Interrupt { everything: Some(format!("stop-{i}")), restart_with: Vec::new() })
            .unwrap();
        rig.send("parent", HarnessId::Mock, &format!("quick {i}"));
        rig.until("the parent answers and rests", |r| {
            let row = r.row();
            row.status == SessionStatus::Idle && row.last_completed_turn.is_some() && row.last_completed_turn != last
        })
        .await;
        last = rig.row().last_completed_turn;
    }
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archiving_the_parent_stops_its_children() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    rig.core.workspace.set_chat_archived("parent", true).unwrap();
    rig.until("a is stopped", |r| r.status_of("a") == Some(SessionStatus::Idle)).await;
    rig.until("nothing is waited on", |r| r.row().waiting.is_none()).await;
    assert!(rig.wakes().is_empty());
    rig.core.shutdown().await;
}

fn remote_row(chat: &str, completed: Option<&str>, status: SessionStatus) -> Session {
    let now = chrono::Utc::now();
    Session {
        last_turn_outcome: completed.map(|_| NativeTurnOutcome {
            status: DoneStatus::Completed,
            finished_at: now,
            resumes: false,
        }),
        terminal_activity: None,
        last_completed_turn: completed.map(str::to_owned),
        chat_id: chat.into(),
        device_id: "other-device".into(),
        status,
        started_at: None,
        updated_at: now,
        running_subagents: 0,
        background_tasks: Vec::new(),
        waiting: None,
        blocked_on_wait: false,
        pending_steers: Vec::new(),
        stopped: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wait_on_another_device_survives_a_restart_and_a_quiet_spell() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), false);
    rig.child("far", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
    rig.core.workspace.record_session(&remote_row("far", None, SessionStatus::Working));
    rig.parent_parked().await;
    rig.until("it runs over there", |r| {
        r.core.sessions.delegations().of_parent("parent")[0].status == DelegatedStatus::Running
    })
    .await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);

    let rig = Rig::watch(assemble(dir.path(), &stage, false), stage);
    rig.until("it waits again after the restart", |r| {
        r.core
            .sessions
            .session_status("parent")
            .and_then(|s| s.waiting)
            .is_some_and(|w| w.on.len() == 1 && w.on[0].child_chat_id.as_deref() == Some("far"))
    })
    .await;
    let mut quiet = remote_row("far", None, SessionStatus::Working);
    quiet.updated_at -= chrono::Duration::hours(6);
    rig.core.workspace.record_session(&quiet);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let task = rig.tasks().await.remove(0);
    assert_eq!(task.task.status, DelegatedStatus::Running);
    assert!(task.unreachable, "said to be out of reach, not failed");
    assert!(rig.wakes().is_empty());

    rig.core.workspace.record_session(&remote_row("far", Some("turn-1"), SessionStatus::Idle));
    rig.finished().await;
    let (notice, body) = rig.wakes().remove(0);
    assert_eq!(notice.tasks[0].device_id, "other-device");
    assert_eq!(notice.tasks[0].status, DelegatedStatus::Completed);
    assert!(body.contains("read_chat"), "{body}");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_lost_to_a_restart_is_sent_again() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), false);
    rig.child("far", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
    rig.parent_parked().await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);
    let store = find(dir.path(), "delegated-tasks.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
    state["tasks"][0]["status"] = json!("completed");
    state["tasks"][0]["result"] = json!("the parser is fixed");
    state["tasks"][0]["deliveryState"] = json!("delivered");
    state["tasks"][0]["deliveryMessageId"] = json!("delegated-lost");
    std::fs::write(&store, serde_json::to_vec(&state).unwrap()).unwrap();

    let rig = Rig::watch(assemble(dir.path(), &stage, false), stage);
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    assert!(rig.wakes()[0].1.contains("the parser is fixed"));
    rig.core.shutdown().await;
}

fn find(dir: &Path, name: &str) -> std::path::PathBuf {
    let mut left = vec![dir.to_path_buf()];
    while let Some(at) = left.pop() {
        for entry in std::fs::read_dir(&at).unwrap().flatten() {
            if entry.path().is_dir() {
                left.push(entry.path());
            } else if entry.file_name() == name {
                return entry.path();
            }
        }
    }
    panic!("no {name}");
}

async fn answer(rig: &Rig, child: &str, label: &str) {
    let request_id = rig
        .entries(child)
        .iter()
        .flat_map(|e| e.parts.clone())
        .find_map(|p| match p {
            MessagePart::Input { request_id, resolved: false, .. } => Some(request_id),
            _ => None,
        })
        .unwrap();
    rig.core
        .doc_host
        .queue_command(
            child,
            SessionCommandPayload::RespondInput {
                request_id,
                answers: vec![UserInputAnswer {
                    question_id: "q1".into(),
                    labels: vec![label.into()],
                }],
            },
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_childs_question_wakes_the_parent() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Opencode, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Opencode, "ask", "always").await;
    rig.parent_parked().await;
    rig.until("the parent is asked", |r| r.wakes().len() == 1).await;
    let (notice, body) = rig.wakes().remove(0);
    assert_eq!(notice.kind, WakeKind::Question);
    assert_eq!(notice.tasks[0].chat_id, "a");
    assert!(body.contains("Which branch?") && body.contains("main | next") && body.contains("request="), "{body}");
    rig.until("it waits on", |r| {
        let row = r.row();
        row.status == SessionStatus::Idle && row.waiting.is_some()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.wakes().len(), 1);
    answer(&rig, "a", "next").await;
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 2);
    assert!(rig.wakes()[1].1.contains("answered next"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_answered_first_and_every_approval_stay_the_persons() {
    for (prompt, label, grace) in [
        ("ask", "main", Duration::from_secs(600)),
        ("approve", "Yes", Duration::from_millis(50)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), true);
        rig.core.sessions.delegations().set_timing(Timing { question_grace: grace, ..fast() });
        rig.child("a", HarnessId::Opencode, &rig.core.device_id);
        rig.parent_working().await;
        rig.delegate("a", HarnessId::Opencode, prompt, "always").await;
        rig.parent_parked().await;
        rig.until("the child asks", |r| {
            r.core.sessions.delegations().of_parent("parent")[0].status == DelegatedStatus::AwaitingInput
        })
        .await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(rig.wakes().is_empty(), "{prompt}");
        answer(&rig, "a", label).await;
        rig.finished().await;
        let wakes = rig.wakes();
        assert_eq!(wakes.len(), 1, "{prompt}: the result alone");
        assert_eq!(wakes[0].0.kind, WakeKind::Results);
        assert!(rig.tasks().await[0].task.input.is_none());
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acknowledged_and_cancelled_tasks_release_the_parent_without_a_wake() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), false);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.child("b", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    let a = rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    let b = rig.delegate("b", HarnessId::Codex, "hold b", "always").await;
    rig.until("b works", |r| r.status_of("b") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    let update = |task: &str, action: &str| {
        json!({ "chatId": "parent", "taskId": task, "action": action, "status": "completed" })
    };
    rig.rpc(methods::UPDATE_DELEGATED_TASK, update(&a, "acknowledge")).await.unwrap();
    rig.never_completed();
    let cancelled = rig.rpc(methods::UPDATE_DELEGATED_TASK, update(&b, "cancel")).await.unwrap();
    assert_eq!(cancelled["ok"], true);
    rig.until("b is stopped", |r| r.status_of("b") == Some(SessionStatus::Idle)).await;
    rig.finished().await;
    assert!(rig.wakes().is_empty());
    assert_eq!(rig.row().last_turn_outcome.map(|o| o.status), Some(DoneStatus::Completed));
    let other = rig
        .rpc(methods::UPDATE_DELEGATED_TASK, json!({ "chatId": "a", "taskId": b, "action": "cancel" }))
        .await
        .unwrap();
    assert_eq!(other["ok"], false);
    rig.rpc(
        methods::REGISTER_DELEGATED_TASK,
        json!({ "chatId": "a", "childChatId": "b", "messageId": "m" }),
    )
    .await
    .unwrap_err();
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_follow_up_is_a_task_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "first", "always").await;
    rig.parent_parked().await;
    rig.finished().await;
    let first_end = rig.row().last_completed_turn;
    rig.delegate("a", HarnessId::Codex, "hold second", "always").await;
    rig.until("it waits on the follow-up", |r| r.row().waiting.is_some()).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.wakes().len(), 1);
    rig.stage.open("second");
    rig.until("the follow-up's result finishes it", |r| {
        let row = r.row();
        row.waiting.is_none() && row.last_completed_turn != first_end
    })
    .await;
    assert_eq!(rig.wakes().len(), 2);
    assert!(rig.wakes()[1].1.contains("result second"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_the_engines_stop_cut_off_goes_on_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    assert!(rig.wakes().is_empty());
    drop(rig);

    let rig = Rig::watch(assemble(dir.path(), &stage, true), stage);
    rig.until("a is picked back up", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(rig.wakes().is_empty(), "{:?}", rig.wakes());
    rig.until("its parent waits on", |r| {
        r.core.sessions.session_status("parent").is_some_and(|s| s.waiting.is_some())
    })
    .await;
    rig.stage.open("a");
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    assert_eq!(rig.wakes()[0].0.tasks[0].status, DelegatedStatus::Completed);
    rig.core.shutdown().await;
}

impl Rig {
    fn side_chat(&self, id: &str, parent: &str, kind: ChildKind) {
        self.core
            .workspace
            .create_chat_hosted(
                id,
                None,
                Some(&self.core.device_id),
                None,
                Some(config(HarnessId::Codex)),
                Some(std::env::temp_dir().display().to_string()),
                Some(parent.into()),
                Some(kind),
            )
            .unwrap();
    }

    fn command(&self, chat: &str, payload: SessionCommandPayload) -> String {
        self.core.doc_host.queue_command(chat, payload).unwrap()
    }

    fn stop(&self, chat: &str) -> String {
        self.command(chat, SessionCommandPayload::Interrupt { everything: None, restart_with: Vec::new() })
    }

    async fn acted_on(&self, chat: &str, command_id: &str) -> SessionCommandStatus {
        let status = |r: &Self| {
            let commands = r.core.doc_host.open(chat).unwrap().doc().read_commands().unwrap();
            commands.into_iter().find(|c| c.id == command_id).unwrap().status
        };
        self.until("the command is acted on", |r| status(r) != SessionCommandStatus::Pending).await;
        status(self)
    }

    async fn stop_everything(&self) -> Value {
        let reply = self.rpc(methods::STOP_EVERYTHING, json!({ "chatId": "parent" })).await.unwrap();
        self.acted_on("parent", reply["commandId"].as_str().unwrap()).await;
        reply
    }

    async fn resume_everything(&self) {
        let reply = self.rpc(methods::RESUME_EVERYTHING, json!({ "chatId": "parent" })).await.unwrap();
        assert_eq!(
            self.acted_on("parent", reply["commandId"].as_str().unwrap()).await,
            SessionCommandStatus::Applied
        );
    }

    async fn started(&self, chat: &str, prompt: &str, times: usize) {
        self.until(&format!("{chat} runs {prompt:?} for the {times}. time"), |r| {
            r.status_of(chat) == Some(SessionStatus::Working) && r.ran(prompt) == times
        })
        .await;
    }

    async fn idle(&self, chat: &str) {
        self.until(&format!("{chat} is idle"), |r| r.status_of(chat) == Some(SessionStatus::Idle)).await;
    }

    fn ran(&self, prompt: &str) -> usize {
        self.stage.prompts.lock().unwrap().iter().filter(|p| *p == prompt).count()
    }

    fn commands(&self, chat: &str) -> Vec<SessionCommandPayload> {
        let commands = self.core.doc_host.open(chat).unwrap().doc().read_commands().unwrap();
        commands.into_iter().map(|c| c.payload).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_this_chat_leaves_its_children_running_and_they_still_wake_it() {
    for persistent in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), persistent);
        rig.child("a", HarnessId::Codex, &rig.core.device_id);
        rig.side_chat("side", "parent", ChildKind::Side);
        rig.parent_working().await;
        rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
        rig.send("side", HarnessId::Codex, "hold side");
        rig.started("a", "hold a", 1).await;
        rig.started("side", "hold side", 1).await;
        let stop = rig.stop("parent");
        assert_eq!(rig.acted_on("parent", &stop).await, SessionCommandStatus::Applied);
        rig.until("the parent waits on a", |r| {
            let row = r.row();
            row.status == SessionStatus::Idle && row.waiting.is_some()
        })
        .await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(rig.status_of("a"), Some(SessionStatus::Working), "persistent {persistent}");
        assert_eq!(rig.status_of("side"), Some(SessionStatus::Working));
        assert_eq!(rig.ran("hold main"), 1, "the stopped turn stays stopped");
        assert!(rig.row().stopped.is_none(), "nothing to resume");
        rig.stage.open("a");
        rig.until("the result wakes it", |r| r.wakes().len() == 1).await;
        assert!(rig.wakes()[0].1.contains("result a"));
        rig.finished().await;
        rig.stage.open("side");
        rig.idle("side").await;
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_a_chat_that_only_waits_leaves_it_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.started("a", "hold a", 1).await;
    rig.parent_parked().await;
    for _ in 0..2 {
        let stop = rig.stop("parent");
        rig.acted_on("parent", &stop).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.status_of("a"), Some(SessionStatus::Working));
    assert!(rig.row().waiting.is_some());
    rig.never_completed();
    rig.stage.open("a");
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sent_just_before_the_stop_runs_while_the_children_go_on() {
    for persistent in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), persistent);
        rig.child("a", HarnessId::Codex, &rig.core.device_id);
        rig.parent_working().await;
        rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
        rig.started("a", "hold a", 1).await;
        rig.send("parent", HarnessId::Mock, "one more thing");
        rig.stop("parent");
        rig.until("the message runs", |r| r.ran("one more thing") == 1).await;
        rig.until("the parent waits again", |r| {
            let row = r.row();
            row.status == SessionStatus::Idle && row.waiting.is_some()
        })
        .await;
        assert_eq!(rig.status_of("a"), Some(SessionStatus::Working), "persistent {persistent}");
        assert_eq!(rig.ran("hold main"), 1);
        rig.stage.open("a");
        rig.finished().await;
        assert_eq!(rig.ran("one more thing"), 1);
        assert_eq!(rig.wakes().len(), 1);
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_turn_starts_no_more_children() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("late", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    let stop = rig.stop("parent");
    rig.acted_on("parent", &stop).await;
    rig.idle("parent").await;
    let register = json!({ "chatId": "parent", "childChatId": "late", "messageId": "m", "title": "late" });
    rig.rpc(methods::REGISTER_DELEGATED_TASK, register.clone()).await.unwrap_err();
    rig.send("parent", HarnessId::Mock, "hold next");
    rig.started("parent", "hold next", 1).await;
    rig.rpc(methods::REGISTER_DELEGATED_TASK, register).await.unwrap();
    rig.core.shutdown().await;
}

async fn family(rig: &Rig) {
    for child in ["a", "finished", "alone"] {
        rig.child(child, HarnessId::Codex, &rig.core.device_id);
    }
    rig.side_chat("side", "parent", ChildKind::Side);
    rig.side_chat("deep", "a", ChildKind::Subagent);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.delegate("finished", HarnessId::Codex, "quick", "always").await;
    rig.delegate("alone", HarnessId::Codex, "hold alone", "always").await;
    rig.send("side", HarnessId::Codex, "hold side");
    rig.send("deep", HarnessId::Codex, "hold talking deep");
    for (chat, prompt) in [
        ("a", "hold a"),
        ("alone", "hold alone"),
        ("side", "hold side"),
        ("deep", "hold talking deep"),
    ] {
        rig.started(chat, prompt, 1).await;
    }
    rig.until("one has finished", |r| {
        r.core
            .sessions
            .delegations()
            .of_parent("parent")
            .iter()
            .any(|t| t.child_chat_id == "finished" && t.status == DelegatedStatus::Completed)
    })
    .await;
    let stop = rig.stop("alone");
    rig.acted_on("alone", &stop).await;
    rig.idle("alone").await;
}

fn everything_is_idle(rig: &Rig) -> bool {
    ["parent", "a", "finished", "alone", "side", "deep"]
        .iter()
        .all(|chat| rig.status_of(chat) == Some(SessionStatus::Idle))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_everything_stops_the_family_and_resume_continues_only_what_it_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    family(&rig).await;
    let reply = rig.stop_everything().await;
    assert_eq!(reply["resumable"], true);
    rig.until("all of it is idle", everything_is_idle).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(everything_is_idle(&rig), "nothing restarts on its own");
    assert!(rig.wakes().is_empty());
    let row = rig.row();
    assert!(row.waiting.is_none());
    let stopped = row.stopped.expect("it can be resumed");
    assert!(stopped.own_turn);
    let mut chats = stopped.chats.clone();
    chats.sort();
    assert_eq!(chats, ["a", "deep", "side"]);
    assert_eq!(stopped.stop_ids, [reply["stopId"].as_str().unwrap()]);

    rig.resume_everything().await;
    for (chat, prompt) in [("parent", "hold main"), ("a", "hold a"), ("side", "hold side")] {
        rig.started(chat, prompt, 2).await;
    }
    rig.until("the deep one goes on", |r| {
        r.stage.prompts.lock().unwrap().iter().any(|p| p.contains("go on") && p.contains("hold talking deep"))
    })
    .await;
    assert_eq!(rig.ran("quick"), 1);
    assert_eq!(rig.ran("hold alone"), 1);
    assert_eq!(rig.status_of("alone"), Some(SessionStatus::Idle));
    rig.until("no resume is offered any more", |r| {
        ["parent", "a", "side", "deep"]
            .iter()
            .all(|chat| r.core.sessions.session_status(chat).unwrap().stopped.is_none())
    })
    .await;

    for gate in ["main", "a", "side"] {
        rig.stage.open(gate);
    }
    rig.finished().await;
    let told: Vec<String> = rig
        .wakes()
        .iter()
        .flat_map(|(notice, _)| notice.tasks.iter().map(|t| t.chat_id.clone()))
        .collect();
    assert_eq!(told.iter().filter(|c| *c == "a").count(), 1, "{told:?}");
    assert_eq!(told.iter().filter(|c| *c == "finished").count(), 1, "{told:?}");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_everything_on_a_waiting_chat_waits_again_once_resumed() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.started("a", "hold a", 1).await;
    rig.parent_parked().await;
    rig.stop_everything().await;
    rig.stop_everything().await;
    rig.idle("a").await;
    rig.until("it waits on nothing", |r| r.row().waiting.is_none()).await;
    let stopped = rig.row().stopped.unwrap();
    assert!(!stopped.own_turn, "it had no turn of its own to go on with");
    assert_eq!(stopped.chats, ["a"]);
    rig.resume_everything().await;
    rig.started("a", "hold a", 2).await;
    rig.until("it waits again", |r| r.row().waiting.is_some()).await;
    assert_eq!(rig.ran("hold main"), 1);
    assert_eq!(rig.status_of("parent"), Some(SessionStatus::Idle));
    rig.stage.open("a");
    rig.until("the result wakes it", |r| r.wakes().len() == 1).await;
    rig.finished().await;
    assert!(rig.wakes()[0].1.contains("result a"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn everything_stays_stopped_across_a_restart_and_can_still_be_resumed() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    family(&rig).await;
    rig.core.doc_host.queue_message("parent", "for later", Vec::new()).unwrap();
    rig.stop_everything().await;
    rig.until("all of it is idle", everything_is_idle).await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);
    let before = stage.prompts.lock().unwrap().len();

    let rig = Rig::watch(assemble(dir.path(), &stage, true), stage);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(rig.stage.prompts.lock().unwrap().len(), before, "a restart restarts nothing");
    let rows = rig.core.workspace.merged_sessions(&rig.core.sessions.watch_sessions());
    let row = rows.iter().find(|r| r.chat_id == "parent").unwrap();
    assert!(row.waiting.is_none());
    assert!(row.stopped.as_ref().is_some_and(|s| s.own_turn && s.chats.len() == 3), "{row:?}");
    let queue = || rig.core.doc_host.open("parent").unwrap().doc().read_queue().unwrap();
    assert_eq!(queue().len(), 1);
    assert!(queue()[0].held);

    rig.resume_everything().await;
    for (chat, prompt) in [("parent", "hold main"), ("a", "hold a"), ("side", "hold side")] {
        rig.started(chat, prompt, 2).await;
    }
    assert_eq!(rig.ran("quick"), 1);
    assert_eq!(rig.ran("hold alone"), 1);
    assert_eq!(rig.ran("for later"), 0);
    for gate in ["main", "a", "side"] {
        rig.stage.open(gate);
    }
    rig.finished().await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.ran("for later"), 0, "a held message waits for the person");
    let id = queue()[0].id.clone();
    rig.core.doc_host.send_queued_now("parent", &id).await.unwrap();
    rig.until("it goes once sent", |r| r.ran("for later") == 1).await;
    rig.idle("parent").await;
    let ended: Vec<_> = rig.tasks().await.into_iter().map(|t| (t.task.child_chat_id, t.task.status)).collect();
    assert!(ended.contains(&("alone".to_owned(), DelegatedStatus::Cancelled)), "{ended:?}");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_used_since_the_stop_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.child("b", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.delegate("b", HarnessId::Codex, "hold b", "always").await;
    rig.started("a", "hold a", 1).await;
    rig.started("b", "hold b", 1).await;
    rig.stop_everything().await;
    rig.idle("a").await;
    rig.idle("b").await;
    rig.send("a", HarnessId::Codex, "something else");
    rig.until("the person's message runs", |r| r.ran("something else") == 1).await;
    rig.idle("a").await;
    rig.resume_everything().await;
    rig.started("b", "hold b", 2).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.ran("hold a"), 1, "its old turn isn't taken up again");
    assert_eq!(rig.ran("something else"), 1);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_after_stop_everything_starts_only_this_chat() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.started("a", "hold a", 1).await;
    rig.stop_everything().await;
    rig.idle("a").await;
    rig.send("parent", HarnessId::Mock, "just a question");
    rig.until("it is answered", |r| r.ran("just a question") == 1).await;
    rig.idle("parent").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig.status_of("a"), Some(SessionStatus::Idle));
    let stopped = rig.row().stopped.expect("its side chats can still be resumed");
    assert!(!stopped.own_turn);
    rig.resume_everything().await;
    rig.started("a", "hold a", 2).await;
    assert_eq!(rig.ran("hold main"), 1, "the turn it moved on from stays stopped");
    rig.stage.open("a");
    rig.until("the result wakes it", |r| r.wakes().len() == 1).await;
    rig.core.shutdown().await;
}

fn from_the_parent(text: &str) -> String {
    zeron_proto::agent_messages::delegated_message("main (parent)", "parent", text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn work_handed_over_just_before_stop_everything_is_done_once_resumed() {
    for persistent in [true, false] {
        for delay in [0u64, 2, 10] {
            let dir = tempfile::tempdir().unwrap();
            let rig = Rig::new(dir.path(), persistent);
            rig.child("a", HarnessId::Codex, &rig.core.device_id);
            rig.parent_working().await;
            let work = from_the_parent("look into it");
            rig.delegate("a", HarnessId::Codex, &work, "always").await;
            tokio::time::sleep(Duration::from_millis(delay)).await;
            rig.stop_everything().await;
            rig.idle("parent").await;
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert!(rig.wakes().is_empty(), "persistent {persistent}, after {delay} ms");
            rig.resume_everything().await;
            rig.until("the child does its work", |r| {
                r.ran(&work) >= 1
                    && r.core.sessions.delegations().of_parent("parent")[0].status == DelegatedStatus::Completed
            })
            .await;
            rig.stage.open("main");
            rig.finished().await;
            assert_eq!(rig.wakes().len(), 1, "persistent {persistent}, after {delay} ms");
            rig.core.shutdown().await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_side_chats_held_messages_go_on_as_who_sent_them_needs() {
    for moved_on in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), true);
        rig.child("a", HarnessId::Codex, &rig.core.device_id);
        rig.parent_working().await;
        rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
        rig.started("a", "hold a", 1).await;
        let theirs = from_the_parent("and this too");
        rig.core.doc_host.queue_message("a", &theirs, Vec::new()).unwrap();
        rig.core.doc_host.queue_message("a", "from the person", Vec::new()).unwrap();
        rig.stop_everything().await;
        rig.idle("a").await;
        let held = || -> Vec<bool> {
            let queue = rig.core.doc_host.open("a").unwrap().doc().read_queue().unwrap();
            queue.into_iter().map(|row| row.held).collect()
        };
        rig.until("both are held", |_| held() == [true, true]).await;
        if moved_on {
            rig.send("a", HarnessId::Codex, "something else");
            rig.until("the person's message runs", |r| r.ran("something else") == 1).await;
            rig.idle("a").await;
            assert_eq!(held(), [true, true]);
        }
        rig.resume_everything().await;
        if !moved_on {
            rig.started("a", "hold a", 2).await;
            assert_eq!(rig.ran(&theirs), 0);
            rig.stage.open("a");
        }
        rig.until("the parent's message follows", |r| r.ran(&theirs) == 1).await;
        rig.idle("a").await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(rig.ran("from the person"), 0, "moved on {moved_on}");
        assert_eq!(held(), [true], "moved on {moved_on}");
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_elsewhere_is_stopped_and_resumed_as_its_zeron_allows() {
    for newer in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), true);
        rig.child("far", HarnessId::Codex, "other-device");
        let capabilities = if newer { vec![zeron_proto::capabilities::STOP_EVERYTHING_V1.to_owned()] } else { vec![] };
        let device: zeron_proto::Device = serde_json::from_value(json!({
            "id": "other-device", "name": "Other", "platform": "linux", "capabilities": capabilities,
        }))
        .unwrap();
        rig.core.workspace.upsert_device_row(&device);
        rig.parent_working().await;
        rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
        rig.core.workspace.record_session(&remote_row("far", None, SessionStatus::Working));
        rig.parent_parked().await;
        let reply = rig.stop_everything().await;
        let stop_id = reply["stopId"].as_str().unwrap().to_owned();
        assert!(rig.commands("far").iter().any(
            |c| matches!(c, SessionCommandPayload::Interrupt { everything: Some(id), .. } if *id == stop_id)
        ));
        let mut row = remote_row("far", None, SessionStatus::Idle);
        row.last_turn_outcome = Some(NativeTurnOutcome {
            status: DoneStatus::Interrupted,
            finished_at: chrono::Utc::now(),
            resumes: false,
        });
        rig.core.workspace.record_session(&row);
        rig.resume_everything().await;
        let resumed = rig.commands("far").into_iter().last().unwrap();
        match resumed {
            SessionCommandPayload::ResumeStopped { stop_id: Some(id) } if newer => assert_eq!(id, stop_id),
            SessionCommandPayload::Steer { .. } if !newer => {}
            other => panic!("newer {newer}: {other:?}"),
        }
        rig.until("it waits again", |r| r.row().waiting.is_some()).await;
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_on_an_older_zeron_can_be_stopped_but_not_resumed() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("far", HarnessId::Codex, "other-device");
    let reply = rig.rpc(methods::STOP_EVERYTHING, json!({ "chatId": "far" })).await.unwrap();
    assert_eq!(reply["resumable"], false);
    assert!(reply["commandId"].is_string() && reply["stopId"].is_string());
    let sent = serde_json::to_value(rig.commands("far").last().unwrap()).unwrap();
    assert_eq!(sent, json!({ "kind": "interrupt", "everything": reply["stopId"] }));
    rig.rpc(methods::RESUME_EVERYTHING, json!({ "chatId": "far" })).await.unwrap_err();
    rig.core.shutdown().await;
}
