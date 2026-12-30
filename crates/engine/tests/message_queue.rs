use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;

use zeron_doc::{
    MessagePart, MessageRole, QueueDeliveryGate, SessionCommandPayload, SessionMessageEntry,
};
use zeron_engine::doc_host::{
    BeginQueueEditOutcome, FinishQueueEditAction, FinishQueueEditOutcome,
};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode,
    UserInputQuestion,
};

const CHAT: &str = "chat-queue";

struct HeldHarness {
    id: HarnessId,
    steering: SteeringMode,
    finish: tokio::sync::broadcast::Sender<()>,
    prompts: Arc<Mutex<Vec<String>>>,
    requests: Mutex<Vec<RunRequest>>,
    mailbox_gate: Mutex<Option<Arc<tokio::sync::Notify>>>,
    asks: bool,
}

impl HeldHarness {
    fn new(steering: SteeringMode) -> (Arc<Self>, Arc<Mutex<Vec<String>>>) {
        Self::build(steering, false)
    }

    fn asking(steering: SteeringMode) -> (Arc<Self>, Arc<Mutex<Vec<String>>>) {
        Self::build(steering, true)
    }

    fn build(steering: SteeringMode, asks: bool) -> (Arc<Self>, Arc<Mutex<Vec<String>>>) {
        Self::build_as(HarnessId::Mock, steering, asks)
    }

    fn build_as(
        id: HarnessId,
        steering: SteeringMode,
        asks: bool,
    ) -> (Arc<Self>, Arc<Mutex<Vec<String>>>) {
        let (finish, _) = tokio::sync::broadcast::channel(16);
        let prompts = Arc::new(Mutex::new(Vec::new()));
        (
            Arc::new(Self {
                id,
                steering,
                finish,
                prompts: prompts.clone(),
                requests: Mutex::new(Vec::new()),
                mailbox_gate: Mutex::new(None),
                asks,
            }),
            prompts,
        )
    }
}

#[async_trait]
impl Harness for HeldHarness {
    fn id(&self) -> HarnessId {
        self.id
    }
    fn display_name(&self) -> &str {
        "Held"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        self.steering
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.prompts.lock().unwrap().push(request.prompt.clone());
        self.requests.lock().unwrap().push(request.clone());
        let answer = self.asks.then(|| {
            (controls.request_input)(vec![UserInputQuestion {
                note: None,
                id: "q1".into(),
                header: "Choose".into(),
                question: "which one?".into(),
                options: vec!["a".into(), "b".into()],
                prefill: None,
                multiline: false,
                multi_select: false,
            }])
        });
        let finish = self.finish.subscribe();
        let steering = controls.steering;
        let prompts = self.prompts.clone();
        let gate = self.mailbox_gate.lock().unwrap().take();
        let harness_id = self.id;
        let session_id = format!("sess-queue-{}", harness_id.as_str());
        let done_session_id = session_id.clone();
        let started = futures::stream::iter(vec![Ok(AgentEvent::SessionStarted {
            harness: harness_id,
            model: request.model.clone().unwrap_or_else(|| "mock-1".into()),
            tools: vec![],
            cwd: request.cwd.clone(),
            session_id,
            assistant_message_id: format!("a-{}", request.prompt),
        })]);
        let done = futures::stream::unfold(
            (finish, steering, prompts, done_session_id, false),
            |(mut finish, mut steering, prompts, done_session_id, ended)| async move {
                if ended {
                    return None;
                }
                let (event, ended) = tokio::select! {
                    _ = finish.recv() => (AgentEvent::Done { status: DoneStatus::Completed, result: None, error: None, session_id: Some(done_session_id.clone()) }, true),
                    steer = steering.recv() => match steer {
                        Some(message) => {
                            prompts.lock().unwrap().push(message.prompt);
                            (AgentEvent::Steered { assistant_message_id: None, next_assistant_message_id: Some(uuid::Uuid::new_v4().to_string()) }, false)
                        }
                        None => (AgentEvent::Done { status: DoneStatus::Completed, result: None, error: None, session_id: Some(done_session_id.clone()) }, true),
                    }
                };
                Some((Ok(event), (finish, steering, prompts, done_session_id, ended)))
            },
        );
        let gated = futures::stream::once(async move {
            if let Some(gate) = gate {
                gate.notified().await;
            }
            done
        })
        .flatten();
        Ok(started
            .chain(gated)
            .inspect(move |_| {
                let _ = &answer;
            })
            .boxed())
    }
}

async fn wait_for<F>(mut predicate: F, what: &str)
where
    F: FnMut() -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn queue_texts(core: &EngineCore) -> Vec<String> {
    core.doc_host
        .open(CHAT)
        .ok()
        .and_then(|h| h.doc().read_queue().ok())
        .unwrap_or_default()
        .into_iter()
        .map(|item| item.text)
        .collect()
}

fn user_messages(core: &EngineCore) -> Vec<String> {
    let entries: Vec<SessionMessageEntry> = core
        .doc_host
        .open(CHAT)
        .ok()
        .and_then(|h| h.doc().read_entries().ok())
        .unwrap_or_default();
    entries
        .iter()
        .filter(|e| e.role == MessageRole::User)
        .map(|e| {
            e.parts
                .iter()
                .filter_map(|p| match p {
                    MessagePart::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("")
        })
        .collect()
}

fn user_message_id(core: &EngineCore, text: &str) -> Option<String> {
    core.doc_host
        .open(CHAT)
        .ok()?
        .doc()
        .read_entries()
        .ok()?
        .into_iter()
        .find(|entry| {
            entry.role == MessageRole::User
                && entry.parts.iter().any(
                    |part| matches!(part, MessagePart::Text { text: body, .. } if body == text),
                )
        })
        .map(|entry| entry.id)
}

async fn setup(steering: SteeringMode) -> (EngineCore, Arc<HeldHarness>, Arc<Mutex<Vec<String>>>) {
    setup_with(HeldHarness::new(steering)).await
}

async fn setup_asking(
    steering: SteeringMode,
) -> (EngineCore, Arc<HeldHarness>, Arc<Mutex<Vec<String>>>) {
    setup_with(HeldHarness::asking(steering)).await
}

async fn setup_with(
    built: (Arc<HeldHarness>, Arc<Mutex<Vec<String>>>),
) -> (EngineCore, Arc<HeldHarness>, Arc<Mutex<Vec<String>>>) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.keep();
    let (harness, prompts) = built;
    let core = assemble_at(&path.join("data"), harness.clone());
    create_chat(&core).await;
    (core, harness, prompts)
}

fn assemble_at(path: &std::path::Path, harness: Arc<HeldHarness>) -> EngineCore {
    let registry = HarnessRegistry::new();
    registry.register(harness);
    let core = EngineCore::assemble(path, Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");
    core.sessions.set_no_ipc_port();
    core
}

async fn create_chat(core: &EngineCore) {
    let client = zeron_rpc::memory_client(core.rpc_service());
    client
        .call(
            zeron_rpc::methods::MUTATE,
            serde_json::json!({
                "op": "createChat",
                "chatId": CHAT,
                "deviceId": core.device_id,
            }),
        )
        .await
        .expect("createChat");
    core.workspace
        .rename_chat(CHAT, "Pre-titled")
        .expect("rename chat");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_drains_immediately_when_the_agent_is_idle() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    let queued_id = core
        .doc_host
        .queue_message(CHAT, "first", Vec::new())
        .expect("queue message");

    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "first"),
        "the queued message to dispatch",
    )
    .await;
    wait_for(
        || user_message_id(&core, "first").as_deref() == Some(queued_id.as_str()),
        "the queue id to become the transcript message id",
    )
    .await;
    wait_for(|| queue_texts(&core).is_empty(), "the queue to empty").await;

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_holds_during_a_turn_and_flushes_in_order_at_its_end() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    let second_id = core
        .doc_host
        .queue_message(CHAT, "second", Vec::new())
        .expect("queue second");
    let third_id = core
        .doc_host
        .queue_message(CHAT, "third", Vec::new())
        .expect("queue third");

    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(queue_texts(&core), vec!["second", "third"]);
    assert!(!prompts.lock().unwrap().iter().any(|p| p == "second"));

    let _ = harness.finish.send(());
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "second"),
        "the queue to flush at turn end",
    )
    .await;
    wait_for(
        || user_message_id(&core, "second").as_deref() == Some(second_id.as_str()),
        "the held queue id to become the next-turn message id",
    )
    .await;
    assert_eq!(
        queue_texts(&core),
        vec!["third"],
        "only the head goes: the next turn is now running"
    );

    let _ = harness.finish.send(());
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "third"),
        "the rest of the queue to flush",
    )
    .await;
    wait_for(
        || user_message_id(&core, "third").as_deref() == Some(third_id.as_str()),
        "the next held queue id to remain stable too",
    )
    .await;
    let order = prompts.lock().unwrap().clone();
    let sent: Vec<&String> = order
        .iter()
        .filter(|p| ["opening", "second", "third"].contains(&p.as_str()))
        .collect();
    assert_eq!(
        sent,
        vec!["opening", "second", "third"],
        "queued messages keep their order"
    );

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_restores_the_queue_frozen_until_an_explicit_send() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let (before_harness, before_prompts) = HeldHarness::new(SteeringMode::TurnBoundary);
    let before = assemble_at(&data_dir, before_harness);
    create_chat(&before).await;

    before
        .doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || {
            before_prompts
                .lock()
                .unwrap()
                .iter()
                .any(|p| p == "opening")
        },
        "the opening turn to start",
    )
    .await;
    let queued_id = before
        .doc_host
        .queue_message(CHAT, "after restart", Vec::new())
        .expect("queue recovered message");
    wait_for(
        || queue_texts(&before) == vec!["after restart"],
        "the follow-up to remain queued",
    )
    .await;

    before.shutdown().await;
    drop(before);

    let (after_harness, after_prompts) = HeldHarness::new(SteeringMode::TurnBoundary);
    let after = assemble_at(&data_dir, after_harness);
    assert_eq!(queue_texts(&after), vec!["after restart"]);
    wait_for(
        || after_prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the interrupted opening turn to be picked back up",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        !after_prompts
            .lock()
            .unwrap()
            .iter()
            .any(|p| p == "after restart"),
        "startup must not dispatch a recovered queue"
    );
    assert_eq!(queue_texts(&after), vec!["after restart"]);

    assert!(
        after
            .doc_host
            .send_queued_now(CHAT, &queued_id)
            .await
            .expect("explicit send succeeds")
    );
    wait_for(
        || {
            after_prompts
                .lock()
                .unwrap()
                .iter()
                .any(|p| p == "after restart")
        },
        "the explicit send to thaw the recovered queue",
    )
    .await;

    after.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_a_turn_freezes_the_queue_until_an_explicit_send() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    for text in ["second", "third"] {
        core.doc_host
            .queue_message(CHAT, text, Vec::new())
            .expect("queue follow-up");
    }
    let second_id = core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_queue()
        .unwrap()[0]
        .id
        .clone();

    core.doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt { everything: None, restart_with: Vec::new() })
        .expect("queue interrupt");
    wait_for(
        || !core.sessions.turn_in_flight(CHAT),
        "the interrupted turn to settle",
    )
    .await;

    core.doc_host
        .update_queued_message(CHAT, &second_id, "second edited")
        .expect("edit frozen row");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(queue_texts(&core), vec!["second edited", "third"]);
    assert!(
        !prompts.lock().unwrap().iter().any(|p| p == "second edited"),
        "Cancel must not turn a queued row into a new inference"
    );

    core.doc_host
        .send_queued_now(CHAT, &second_id)
        .await
        .expect("explicit queue send");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "second edited"),
        "the explicitly selected row to start",
    )
    .await;
    assert_eq!(queue_texts(&core), vec!["third"]);

    let _ = harness.finish.send(());
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "third"),
        "normal draining to resume after the explicit send",
    )
    .await;
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_command_for_a_turn_boundary_agent_waits_in_the_queue_for_the_turn_end() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the turn to start",
    )
    .await;

    core.doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Steer {
                prompt: "and also this".into(),
                message_id: Some("m-steer".into()),
            },
        )
        .expect("queue steer command");
    wait_for(
        || queue_texts(&core) == vec!["and also this".to_owned()],
        "the steer to wait in the queue",
    )
    .await;
    assert_eq!(user_messages(&core), vec!["opening".to_owned()]);
    assert!(!prompts.lock().unwrap().iter().any(|p| p == "and also this"));
    assert_eq!(
        harness.requests.lock().unwrap().len(),
        1,
        "steering must not restart the runtime"
    );

    let _ = harness.finish.send(());
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "and also this"),
        "delivery at the turn end",
    )
    .await;
    wait_for(
        || user_messages(&core) == vec!["opening".to_owned(), "and also this".to_owned()],
        "the steer in the transcript after the first turn",
    )
    .await;
    assert_eq!(
        user_message_id(&core, "and also this").as_deref(),
        Some("m-steer")
    );
    assert!(queue_texts(&core).is_empty());
    let _ = harness.finish.send(());
    core.shutdown().await;
}

fn steer(core: &EngineCore, id: &str, prompt: &str) {
    core.doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Steer {
                prompt: prompt.into(),
                message_id: Some(id.into()),
            },
        )
        .expect("queue steer command");
}

fn stop(core: &EngineCore, everything: Option<&str>) -> String {
    core.doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Interrupt {
                everything: everything.map(str::to_owned),
                restart_with: Vec::new(),
            },
        )
        .expect("queue interrupt")
}

async fn late_stop(core: &EngineCore, pressed_at: i64, seen: String) -> zeron_doc::SessionCommandStatus {
    let late = zeron_doc::SessionCommandEntry {
        id: "late-stop".into(),
        issued_by: "phone".into(),
        issued_at: pressed_at,
        based_on: Some(zeron_doc::CommandBasedOn {
            turn_id: Some(seen),
            frontier: None,
        }),
        expires_at: None,
        status: zeron_doc::SessionCommandStatus::Pending,
        resolution: None,
        payload: SessionCommandPayload::Interrupt { everything: None, restart_with: Vec::new() },
    };
    let handle = core.doc_host.open(CHAT).unwrap();
    handle.doc().queue_command(&late).unwrap();
    core.doc_host.drain_commands(&handle).await;
    acted_on(core, "late-stop").await
}

async fn acted_on(core: &EngineCore, command_id: &str) -> zeron_doc::SessionCommandStatus {
    let status = || {
        core.doc_host
            .open(CHAT)
            .unwrap()
            .doc()
            .read_commands()
            .unwrap()
            .into_iter()
            .find(|c| c.id == command_id)
            .unwrap()
            .status
    };
    wait_for(
        || status() != zeron_doc::SessionCommandStatus::Pending,
        "the command to be acted on",
    )
    .await;
    status()
}

async fn opening_turn(core: &EngineCore, prompts: &Mutex<Vec<String>>) {
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the turn to start",
    )
    .await;
}

fn ran(prompts: &Mutex<Vec<String>>, text: &str) -> usize {
    prompts.lock().unwrap().iter().filter(|p| *p == text).count()
}

fn held_texts(core: &EngineCore) -> Vec<String> {
    let queue = core.doc_host.open(CHAT).unwrap().doc().read_queue().unwrap();
    queue.into_iter().filter(|row| row.held).map(|row| row.text).collect()
}

async fn stop_everything(core: &EngineCore) {
    let stopped = stop(core, Some(&uuid::Uuid::new_v4().to_string()));
    acted_on(core, &stopped).await;
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "the turn to stop").await;
}

async fn resume_everything(core: &EngineCore) {
    let resume = core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::ResumeStopped { stop_id: None })
        .unwrap();
    assert_eq!(acted_on(core, &resume).await, zeron_doc::SessionCommandStatus::Applied);
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

#[tokio::test]
async fn a_message_sent_just_before_a_stop_starts_the_chat_again() {
    for steering in [SteeringMode::TurnBoundary, SteeringMode::StepBoundary] {
        for settled in [false, true] {
            let (core, harness, prompts) = setup(steering).await;
            opening_turn(&core, &prompts).await;
            steer(&core, "m-mid", "use chrome instead");
            if settled {
                wait_for(
                    || {
                        !queue_texts(&core).is_empty()
                            || ran(&prompts, "use chrome instead") == 1
                    },
                    "the message to be taken in",
                )
                .await;
            }
            let runs = harness.requests.lock().unwrap().len();
            stop(&core, None);
            if ran(&prompts, "use chrome instead") == 0 || !settled {
                wait_for(
                    || ran(&prompts, "use chrome instead") >= 1,
                    "the message sent before the Stop to run",
                )
                .await;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(ran(&prompts, "opening"), 1, "{steering:?} {settled}");
            assert!(queue_texts(&core).is_empty(), "{steering:?} {settled}");
            assert_eq!(
                user_messages(&core),
                vec!["opening".to_owned(), "use chrome instead".to_owned()],
                "{steering:?} {settled}: once in the transcript"
            );
            if steering == SteeringMode::TurnBoundary {
                assert_eq!(harness.requests.lock().unwrap().len(), runs + 1);
                assert_eq!(ran(&prompts, "use chrome instead"), 1);
                assert!(core.sessions.turn_in_flight(CHAT));
            }
            core.shutdown().await;
        }
    }
}

fn queue_for_turn_end(core: &EngineCore, text: &str) -> String {
    core.doc_host.queue_message_with_behavior(CHAT, text, Vec::new(), true).unwrap()
}

fn stop_and_start_with(core: &EngineCore, ids: &[&String]) -> String {
    let restart_with = ids.iter().map(|id| (*id).clone()).collect();
    core.doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt { everything: None, restart_with })
        .expect("queue interrupt")
}

#[tokio::test]
async fn a_queued_message_sent_just_before_a_stop_starts_the_chat_again() {
    for steering in [SteeringMode::TurnBoundary, SteeringMode::StepBoundary] {
        let (core, harness, prompts) = setup(steering).await;
        opening_turn(&core, &prompts).await;
        queue_for_turn_end(&core, "later one");
        queue_for_turn_end(&core, "later two");
        let first = queue_for_turn_end(&core, "just now");
        let second = queue_for_turn_end(&core, "and this");
        let pressed = [
            stop_and_start_with(&core, &[&first, &second]),
            stop_and_start_with(&core, &[&first, &second]),
        ];
        let acted = [acted_on(&core, &pressed[0]).await, acted_on(&core, &pressed[1]).await];
        for status in [zeron_doc::SessionCommandStatus::Applied, zeron_doc::SessionCommandStatus::Superseded] {
            assert_eq!(acted.iter().filter(|s| **s == status).count(), 1, "{steering:?} {acted:?}");
        }
        wait_for(|| ran(&prompts, "just now") == 1, "the just-sent message to run").await;
        settle().await;
        assert!(core.sessions.turn_in_flight(CHAT), "{steering:?}: the second press left it running");
        assert_eq!(queue_texts(&core), ["and this", "later one", "later two"], "{steering:?}");
        for (text, left) in [("and this", 2), ("later one", 1), ("later two", 0)] {
            let _ = harness.finish.send(());
            wait_for(|| ran(&prompts, text) == 1, "the next queued message to run").await;
            wait_for(|| queue_texts(&core).len() == left, "it to leave the queue").await;
        }
        assert_eq!(
            *prompts.lock().unwrap(),
            ["opening", "just now", "and this", "later one", "later two"],
            "{steering:?}"
        );
        core.shutdown().await;
    }
}

#[tokio::test]
async fn a_stop_starts_nothing_it_does_not_name_and_nothing_held_back() {
    let (core, _harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    let held = queue_for_turn_end(&core, "held back");
    stop_everything(&core).await;
    assert_eq!(held_texts(&core), ["held back"]);
    steer(&core, "m-new", "something new");
    wait_for(|| ran(&prompts, "something new") == 1, "the new message to run").await;
    queue_for_turn_end(&core, "for later");
    let gone = "no-such-row".to_owned();
    let pressed = stop_and_start_with(&core, &[&held, &gone]);
    assert_eq!(acted_on(&core, &pressed).await, zeron_doc::SessionCommandStatus::Applied);
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "the turn to stop").await;
    settle().await;
    assert_eq!(*prompts.lock().unwrap(), ["opening", "something new"]);
    assert_eq!(queue_texts(&core), ["held back", "for later"]);
    assert_eq!(held_texts(&core), ["held back"]);
    core.shutdown().await;
}

#[tokio::test]
async fn queued_messages_follow_a_just_sent_one_in_their_order_after_a_stop() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    for text in ["later one", "later two"] {
        core.doc_host.queue_message(CHAT, text, Vec::new()).unwrap();
    }
    steer(&core, "m-mid", "do this now");
    wait_for(|| queue_texts(&core).len() == 3, "all three to wait").await;
    stop(&core, None);
    wait_for(|| ran(&prompts, "do this now") == 1, "the just-sent message to run").await;
    assert_eq!(queue_texts(&core), ["later one", "later two"]);
    for (text, left) in [("later one", 1), ("later two", 0)] {
        let _ = harness.finish.send(());
        wait_for(|| ran(&prompts, text) == 1, "the next queued message to run").await;
        wait_for(|| queue_texts(&core).len() == left, "it to leave the queue").await;
    }
    assert_eq!(
        *prompts.lock().unwrap(),
        ["opening", "do this now", "later one", "later two"]
    );
    core.shutdown().await;
}

#[tokio::test]
async fn pressing_stop_twice_is_one_stop_and_a_later_one_stops_the_restarted_turn() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    steer(&core, "m-mid", "use chrome instead");
    let first = stop(&core, None);
    let second = stop(&core, None);
    let pair = [acted_on(&core, &first).await, acted_on(&core, &second).await];
    for status in [zeron_doc::SessionCommandStatus::Applied, zeron_doc::SessionCommandStatus::Superseded] {
        assert_eq!(pair.iter().filter(|s| **s == status).count(), 1, "{pair:?}");
    }
    wait_for(|| ran(&prompts, "use chrome instead") == 1, "the message to run").await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(core.sessions.turn_in_flight(CHAT), "the second press left it running");
    let third = stop(&core, None);
    assert_eq!(acted_on(&core, &third).await, zeron_doc::SessionCommandStatus::Applied);
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "the later Stop to stop it").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(harness.requests.lock().unwrap().len(), 2, "nothing ran again");
    core.shutdown().await;
}

#[tokio::test]
async fn a_stop_for_a_turn_that_just_ended_leaves_the_next_one_alone() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    core.doc_host.queue_message(CHAT, "next in line", Vec::new()).unwrap();
    let handle = core.doc_host.open(CHAT).unwrap();
    let seen = || handle.doc().read_entries().unwrap().last().unwrap().clone();
    wait_for(|| user_messages(&core) == ["opening"], "the turn to show").await;
    let watched = seen().id;
    let pressed_at = chrono::Utc::now().timestamp_millis();
    let _ = harness.finish.send(());
    wait_for(|| ran(&prompts, "next in line") == 1, "the next turn").await;
    wait_for(|| seen().id != watched && core.sessions.turn_in_flight(CHAT), "it to show").await;
    assert_eq!(late_stop(&core, pressed_at, watched).await, zeron_doc::SessionCommandStatus::Superseded);
    assert!(core.sessions.turn_in_flight(CHAT));
    core.shutdown().await;
}

async fn turn_replaced_by_a_message(
    core: &EngineCore,
    harness: &HeldHarness,
    prompts: &Mutex<Vec<String>>,
) -> tempfile::TempDir {
    let elsewhere = tempfile::tempdir().unwrap();
    let mut request = harness.requests.lock().unwrap()[0].clone();
    request.prompt = "over here".into();
    request.cwd = elsewhere.path().display().to_string();
    request.resume = None;
    let message_id = "m-over-here".to_owned();
    let sent = SessionCommandPayload::Run { request, message_id };
    core.doc_host.queue_command(CHAT, sent).unwrap();
    wait_for(|| ran(prompts, "over here") == 1, "the message to replace the turn").await;
    assert_eq!(harness.requests.lock().unwrap().len(), 2);
    elsewhere
}

#[tokio::test]
async fn a_stop_pressed_before_a_message_replaced_the_turn_leaves_that_message_running() {
    for shown in [false, true] {
        let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
        opening_turn(&core, &prompts).await;
        wait_for(|| user_messages(&core) == ["opening"], "the turn to show").await;
        let pressed_at = chrono::Utc::now().timestamp_millis();
        let _elsewhere = turn_replaced_by_a_message(&core, &harness, &prompts).await;

        let seen = user_message_id(&core, if shown { "over here" } else { "opening" }).unwrap();
        let late = late_stop(&core, pressed_at, seen).await;
        assert_eq!(late, zeron_doc::SessionCommandStatus::Superseded, "shown: {shown}");
        settle().await;
        assert!(core.sessions.turn_in_flight(CHAT), "shown: {shown}");

        tokio::time::sleep(Duration::from_millis(700)).await;
        let pressed_again = stop(&core, None);
        assert_eq!(acted_on(&core, &pressed_again).await, zeron_doc::SessionCommandStatus::Applied);
        wait_for(|| !core.sessions.turn_in_flight(CHAT), "a Stop of its own to stop it").await;
        core.shutdown().await;
    }
}

#[tokio::test]
async fn a_stop_pressed_at_a_reply_ends_its_turn_however_slow_that_devices_clock_is() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    wait_for(|| user_messages(&core) == ["opening"], "the turn to show").await;
    let by_that_clock = chrono::Utc::now().timestamp_millis();
    let _elsewhere = turn_replaced_by_a_message(&core, &harness, &prompts).await;
    let reply = SessionMessageEntry {
        id: "the-reply".into(),
        role: MessageRole::Assistant,
        parts: vec![MessagePart::Text { id: "t".into(), text: "on it".into() }],
        created_at: chrono::Utc::now().timestamp_millis(),
        device_id: "engine".into(),
        status: Some(zeron_doc::MessageStatus::Streaming),
        continuation_of: None,
        duration_ms: None,
    };
    core.doc_host.open(CHAT).unwrap().doc().push_message(&reply).unwrap();
    let late = late_stop(&core, by_that_clock, reply.id).await;
    assert_eq!(late, zeron_doc::SessionCommandStatus::Applied);
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "the turn it was pressed at to stop").await;
    core.shutdown().await;
}

#[tokio::test]
async fn a_stop_landing_as_the_turn_ends_never_loses_or_repeats_a_message() {
    for delay in [0u64, 1, 3, 8, 20] {
        let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
        opening_turn(&core, &prompts).await;
        steer(&core, "m-mid", "use chrome instead");
        wait_for(|| queue_texts(&core).len() == 1, "the message to wait").await;
        let _ = harness.finish.send(());
        tokio::time::sleep(Duration::from_millis(delay)).await;
        let pressed = stop(&core, None);
        acted_on(&core, &pressed).await;
        wait_for(|| ran(&prompts, "use chrome instead") >= 1, "the message to run").await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(ran(&prompts, "use chrome instead"), 1, "after {delay} ms");
        assert_eq!(ran(&prompts, "opening"), 1, "after {delay} ms");
        assert!(queue_texts(&core).is_empty());
        core.shutdown().await;
    }
}

#[tokio::test]
async fn stop_everything_holds_what_was_sent_and_queued_until_asked() {
    for settled in [false, true] {
        let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
        opening_turn(&core, &prompts).await;
        for text in ["later one", "later two"] {
            core.doc_host.queue_message(CHAT, text, Vec::new()).unwrap();
        }
        steer(&core, "m-mid", "do this now");
        if settled {
            wait_for(|| queue_texts(&core).len() == 3, "all three to wait").await;
        }
        let stopped = stop(&core, Some("stop-1"));
        acted_on(&core, &stopped).await;
        wait_for(|| !core.sessions.turn_in_flight(CHAT), "the turn to stop").await;
        wait_for(
            || queue_texts(&core) == ["do this now", "later one", "later two"],
            "every message to be held, the just-sent one first",
        )
        .await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(*prompts.lock().unwrap(), ["opening"], "nothing restarts by itself");
        assert_eq!(user_messages(&core), ["opening"], "a held message is in one place");
        assert_eq!(held_texts(&core), ["do this now", "later one", "later two"]);
        core.doc_host.send_queued_now(CHAT, "m-mid").await.expect("send it now");
        wait_for(|| ran(&prompts, "do this now") == 1, "Send now to send it").await;
        for (text, left) in [("later one", 2), ("later two", 1)] {
            let _ = harness.finish.send(());
            wait_for(|| !core.sessions.turn_in_flight(CHAT), "the turn to end").await;
            settle().await;
            assert_eq!(ran(&prompts, text), 0, "each waits to be sent");
            assert_eq!(held_texts(&core).len(), left);
            let queue = core.doc_host.open(CHAT).unwrap().doc().read_queue().unwrap();
            core.doc_host.send_queued_now(CHAT, &queue[0].id).await.expect("send it now");
            wait_for(|| ran(&prompts, text) == 1, "Send now to send the next").await;
        }
        assert!(queue_texts(&core).is_empty());
        assert_eq!(
            *prompts.lock().unwrap(),
            ["opening", "do this now", "later one", "later two"]
        );
        core.shutdown().await;
    }
}

#[tokio::test]
async fn stop_everything_holds_messages_the_agent_accepted_but_never_started() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    let gate = Arc::new(tokio::sync::Notify::new());
    *harness.mailbox_gate.lock().unwrap() = Some(gate.clone());
    opening_turn(&core, &prompts).await;
    for (id, text) in [("m-1", "first steer"), ("m-2", "second steer")] {
        steer(&core, id, text);
        wait_for(|| user_messages(&core).iter().any(|t| t == text), "the agent to take it").await;
    }
    let stopped = stop(&core, Some("stop-1"));
    acted_on(&core, &stopped).await;
    wait_for(|| held_texts(&core) == ["first steer", "second steer"], "both to be held").await;
    assert_eq!(user_messages(&core), ["opening"]);
    settle().await;
    assert_eq!(*prompts.lock().unwrap(), ["opening"]);
    core.shutdown().await;
}

#[tokio::test]
async fn a_plain_stop_reruns_steers_the_agent_never_started_in_order() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    let gate = Arc::new(tokio::sync::Notify::new());
    *harness.mailbox_gate.lock().unwrap() = Some(gate.clone());
    opening_turn(&core, &prompts).await;
    for (id, text) in [("m-1", "first steer"), ("m-2", "second steer")] {
        steer(&core, id, text);
        wait_for(|| user_messages(&core).iter().any(|t| t == text), "the agent to take it").await;
    }
    stop(&core, None);
    wait_for(
        || prompts.lock().unwrap().iter().skip(1).any(|p| p.contains("second steer")),
        "both to run",
    )
    .await;
    let after = prompts.lock().unwrap()[1..].join("\n");
    let at = |text: &str| after.find(text).unwrap_or_else(|| panic!("{text} never ran: {after}"));
    assert!(at("first steer") < at("second steer"));
    assert_eq!(user_messages(&core), ["opening", "first steer", "second steer"]);
    assert!(queue_texts(&core).is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn resume_after_stop_everything_continues_the_turn_and_leaves_what_was_held() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    core.doc_host.queue_message(CHAT, "later", Vec::new()).unwrap();
    let stopped = stop(&core, Some("stop-1"));
    acted_on(&core, &stopped).await;
    let row = core.sessions.session_status(CHAT).unwrap();
    let held = row.stopped.expect("the chat says it can be resumed");
    assert_eq!(held.stop_ids, ["stop-1"]);
    assert!(held.own_turn);
    let resume = core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::ResumeStopped { stop_id: None })
        .unwrap();
    assert_eq!(acted_on(&core, &resume).await, zeron_doc::SessionCommandStatus::Applied);
    wait_for(|| prompts.lock().unwrap().len() == 2, "the turn to go on").await;
    assert!(prompts.lock().unwrap()[1].contains("opening"));
    assert_eq!(user_messages(&core), ["opening"]);
    assert!(core.sessions.session_status(CHAT).unwrap().stopped.is_none());
    assert_eq!(held_texts(&core), ["later"]);
    let _ = harness.finish.send(());
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "the resumed turn to end").await;
    resume_everything(&core).await;
    settle().await;
    assert_eq!(prompts.lock().unwrap().len(), 2, "resuming again does nothing");
    assert_eq!(held_texts(&core), ["later"], "it waits for the person");
    let id = core.doc_host.open(CHAT).unwrap().doc().read_queue().unwrap()[0].id.clone();
    core.doc_host.send_queued_now(CHAT, &id).await.unwrap();
    wait_for(|| ran(&prompts, "later") == 1, "it to go once sent").await;
    assert!(queue_texts(&core).is_empty());
    core.shutdown().await;
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LetGo {
    SendNow,
    SteerNow,
    ReleaseAfterAnEdit,
}

async fn let_go(steering: SteeringMode, how: LetGo, when: &str) {
    let case = format!("{steering:?} {how:?} {when}");
    let (core, harness, prompts) = setup(steering).await;
    opening_turn(&core, &prompts).await;
    let queue = |text: &str| {
        core.doc_host.queue_message_with_behavior(CHAT, text, Vec::new(), true).unwrap()
    };
    let (_first, id) = (queue("first"), queue("second"));
    stop_everything(&core).await;
    assert_eq!(held_texts(&core), ["first", "second"], "{case}");
    if when != "before" {
        resume_everything(&core).await;
        wait_for(|| prompts.lock().unwrap().len() == 2, "the turn to go on").await;
    }
    if when == "after" {
        let _ = harness.finish.send(());
        wait_for(|| !core.sessions.turn_in_flight(CHAT), "it to end").await;
    }
    settle().await;
    assert_eq!(held_texts(&core), ["first", "second"], "{case}");
    match how {
        LetGo::SendNow => {
            assert!(core.doc_host.send_queued_now(CHAT, &id).await.unwrap(), "{case}");
        }
        LetGo::SteerNow => {
            assert!(core.doc_host.steer_queued_now(CHAT, &id).await.unwrap(), "{case}");
        }
        LetGo::ReleaseAfterAnEdit => {
            let begun = core.doc_host.begin_queued_message_edit(CHAT, &id, "phone", "view").await;
            let BeginQueueEditOutcome::Acquired { lease_id, .. } = begun.unwrap() else {
                panic!("the edit is acquired");
            };
            let action = FinishQueueEditAction::ReleaseUnchanged;
            let released = core
                .doc_host
                .finish_queued_message_edit(CHAT, &id, &lease_id, action, None, None)
                .await
                .unwrap();
            assert!(matches!(released, FinishQueueEditOutcome::Released), "{case}");
        }
    }
    if when == "during" {
        settle().await;
        if ran(&prompts, "second") == 0 {
            let _ = harness.finish.send(());
        }
    }
    wait_for(|| ran(&prompts, "second") == 1, &format!("{case}: it to run")).await;
    settle().await;
    assert_eq!(held_texts(&core), ["first"], "{case}: the other stays held");
    assert_eq!(queue_texts(&core), ["first"], "{case}");
    assert_eq!(ran(&prompts, "second"), 1, "{case}");
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_message_can_be_let_go_before_a_resume_during_one_and_after_it() {
    let mut cases = Vec::new();
    for steering in [SteeringMode::TurnBoundary, SteeringMode::StepBoundary] {
        for how in [LetGo::SendNow, LetGo::SteerNow, LetGo::ReleaseAfterAnEdit] {
            cases.extend(["before", "during", "after"].map(|when| let_go(steering, how, when)));
        }
    }
    futures::stream::iter(cases).for_each_concurrent(6, |case| case).await;
}

#[tokio::test]
async fn a_turn_stopped_as_it_started_still_goes_on_with_a_resume() {
    let (core, _harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    wait_for(|| user_message_id(&core, "opening").is_some(), "it to show").await;
    let id = user_message_id(&core, "opening").unwrap();
    core.sessions.cancel_sent_messages(CHAT, vec![id]);
    stop_everything(&core).await;
    resume_everything(&core).await;
    wait_for(|| ran(&prompts, "opening") == 2, "the turn to go on").await;
    assert_eq!(user_messages(&core), ["opening"]);
    core.shutdown().await;
}

#[tokio::test]
async fn what_is_queued_after_a_stop_everything_passes_the_held_messages() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    core.doc_host.queue_message(CHAT, "held back", Vec::new()).unwrap();
    stop_everything(&core).await;
    resume_everything(&core).await;
    wait_for(|| prompts.lock().unwrap().len() == 2, "the turn to go on").await;
    core.doc_host.queue_message(CHAT, "new one", Vec::new()).unwrap();
    settle().await;
    assert_eq!(ran(&prompts, "new one"), 0, "it waits for the turn");
    let _ = harness.finish.send(());
    wait_for(|| ran(&prompts, "new one") == 1, "the new one to follow").await;
    steer(&core, "m-mid", "right after");
    wait_for(|| queue_texts(&core).len() == 2, "it to wait").await;
    stop(&core, None);
    wait_for(|| ran(&prompts, "right after") == 1, "a plain Stop to restart with it").await;
    let _ = harness.finish.send(());
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "it to end").await;
    settle().await;
    assert_eq!(ran(&prompts, "held back"), 0);
    assert_eq!(held_texts(&core), ["held back"]);
    core.shutdown().await;
}

#[tokio::test]
async fn a_new_message_after_a_stop_everything_leaves_the_held_ones_held() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    core.doc_host.queue_message(CHAT, "held back", Vec::new()).unwrap();
    stop_everything(&core).await;
    steer(&core, "m-new", "something new");
    wait_for(|| ran(&prompts, "something new") == 1, "the new message to run").await;
    let _ = harness.finish.send(());
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "it to end").await;
    resume_everything(&core).await;
    settle().await;
    assert_eq!(*prompts.lock().unwrap(), ["opening", "something new"]);
    assert_eq!(held_texts(&core), ["held back"]);
    let id = core.doc_host.open(CHAT).unwrap().doc().read_queue().unwrap()[0].id.clone();
    core.doc_host.steer_queued_now(CHAT, &id).await.unwrap();
    wait_for(|| ran(&prompts, "held back") == 1, "it to go once sent").await;
    core.shutdown().await;
}

#[tokio::test]
async fn held_messages_stay_held_over_a_restart_and_hold_nothing_else_up() {
    let dir = tempfile::tempdir().unwrap();
    let (harness, prompts) = HeldHarness::new(SteeringMode::TurnBoundary);
    let core = assemble_at(dir.path(), harness.clone());
    create_chat(&core).await;
    opening_turn(&core, &prompts).await;
    let id = core.doc_host.queue_message(CHAT, "held back", Vec::new()).unwrap();
    stop_everything(&core).await;
    assert_eq!(held_texts(&core), ["held back"]);
    core.shutdown().await;
    drop(core);

    let core = assemble_at(dir.path(), harness.clone());
    assert_eq!(held_texts(&core), ["held back"]);
    settle().await;
    assert_eq!(*prompts.lock().unwrap(), ["opening"]);
    core.doc_host.queue_message(CHAT, "fresh", Vec::new()).unwrap();
    wait_for(|| ran(&prompts, "fresh") == 1, "a new message to go past it").await;
    let _ = harness.finish.send(());
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "it to end").await;
    settle().await;
    assert_eq!(held_texts(&core), ["held back"]);
    core.doc_host.send_queued_now(CHAT, &id).await.unwrap();
    wait_for(|| ran(&prompts, "held back") == 1, "it to go once sent").await;
    core.shutdown().await;
}

#[tokio::test]
async fn a_held_message_from_another_chats_agent_goes_on_with_a_resume() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    opening_turn(&core, &prompts).await;
    let theirs = zeron_proto::agent_messages::agent_message("Coordinator (139d8682)", "139d8682", "one more thing");
    core.doc_host.queue_message(CHAT, "mine", Vec::new()).unwrap();
    steer(&core, "m-theirs", &theirs);
    wait_for(|| queue_texts(&core).len() == 2, "both to wait").await;
    stop_everything(&core).await;
    assert_eq!(held_texts(&core).len(), 2);
    settle().await;
    assert_eq!(*prompts.lock().unwrap(), ["opening"]);
    resume_everything(&core).await;
    wait_for(|| prompts.lock().unwrap().len() == 2, "the turn to go on").await;
    assert_eq!(held_texts(&core), ["mine"]);
    let _ = harness.finish.send(());
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p.contains("one more thing")),
        "the agent's message to follow",
    )
    .await;
    let _ = harness.finish.send(());
    wait_for(|| !core.sessions.turn_in_flight(CHAT), "it to end").await;
    settle().await;
    assert_eq!(prompts.lock().unwrap().len(), 3);
    assert_eq!(queue_texts(&core), ["mine"]);
    core.shutdown().await;
}

#[tokio::test]
async fn saturated_steering_mailbox_waits_without_restarting_or_losing_messages() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    let gate = Arc::new(tokio::sync::Notify::new());
    *harness.mailbox_gate.lock().unwrap() = Some(gate.clone());
    core.doc_host
        .queue_message(CHAT, "opening", vec![])
        .unwrap();
    wait_for(|| prompts.lock().unwrap().len() == 1, "opening turn").await;
    let sessions = core.sessions.clone();
    let sending = tokio::spawn(async move {
        for i in 0..40 {
            assert!(matches!(
                sessions
                    .steer(CHAT, &format!("burst {i}"), Some(format!("burst-{i}")))
                    .await
                    .unwrap(),
                zeron_engine::SteerOutcome::Accepted
            ));
        }
    });
    wait_for(|| user_messages(&core).len() == 33, "mailbox to fill").await;
    assert!(!sending.is_finished(), "saturation must wait for capacity");
    assert_eq!(harness.requests.lock().unwrap().len(), 1);
    gate.notify_one();
    tokio::time::timeout(Duration::from_secs(5), sending)
        .await
        .unwrap()
        .unwrap();
    wait_for(
        || prompts.lock().unwrap().len() == 41,
        "all accepted messages",
    )
    .await;
    let mut expected = vec!["opening".to_owned()];
    expected.extend((0..40).map(|i| format!("burst {i}")));
    assert_eq!(*prompts.lock().unwrap(), expected);
    assert_eq!(user_messages(&core), expected);
    assert_eq!(harness.requests.lock().unwrap().len(), 1);
    harness.finish.send(()).unwrap();
    core.shutdown().await;
}

#[tokio::test]
async fn interrupt_bypasses_a_saturated_prompt_command_drain() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    *harness.mailbox_gate.lock().unwrap() = Some(Arc::new(tokio::sync::Notify::new()));
    core.doc_host
        .queue_message(CHAT, "opening", vec![])
        .unwrap();
    wait_for(|| prompts.lock().unwrap().len() == 1, "opening turn").await;
    for i in 0..40 {
        core.doc_host
            .queue_command(
                CHAT,
                SessionCommandPayload::Steer {
                    prompt: format!("blocked {i}"),
                    message_id: Some(format!("blocked-{i}")),
                },
            )
            .unwrap();
    }
    wait_for(
        || user_messages(&core).len() >= 34,
        "blocked command after full mailbox",
    )
    .await;
    let interrupt = core
        .doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt { everything: None, restart_with: Vec::new() })
        .unwrap();
    let handle = core.doc_host.open(CHAT).unwrap();
    wait_for(
        || {
            handle
                .doc()
                .read_commands()
                .unwrap()
                .iter()
                .any(|c| c.id == interrupt && c.status == zeron_doc::SessionCommandStatus::Applied)
        },
        "interrupt to bypass blocked prompts",
    )
    .await;
    core.shutdown().await;
}

#[tokio::test]
async fn batched_remote_steers_preserve_every_message_in_order_exactly_once() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .unwrap();
    wait_for(|| prompts.lock().unwrap().len() == 1, "opening turn").await;
    let handle = core.doc_host.open(CHAT).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let expected: Vec<_> = (0..100).map(|i| format!("remote message {i}")).collect();
    for (i, prompt) in expected.iter().enumerate() {
        handle
            .doc()
            .queue_command(&zeron_doc::SessionCommandEntry {
                id: format!("remote-command-{i}"),
                payload: SessionCommandPayload::Steer {
                    prompt: prompt.clone(),
                    message_id: Some(format!("remote-message-{i}")),
                },
                issued_by: "remote-device".into(),
                issued_at: now + i as i64,
                based_on: None,
                expires_at: None,
                status: zeron_doc::SessionCommandStatus::Pending,
                resolution: None,
            })
            .unwrap();
    }
    core.doc_host.drain_commands(&handle).await;
    core.doc_host.drain_commands(&handle).await;
    assert_eq!(queue_texts(&core), expected);
    assert_eq!(user_messages(&core), vec!["opening".to_owned()]);
    assert_eq!(prompts.lock().unwrap().len(), 1);
    assert_eq!(
        harness.requests.lock().unwrap().len(),
        1,
        "a burst must preserve the runtime"
    );
    assert!(
        handle
            .doc()
            .read_commands()
            .unwrap()
            .iter()
            .all(|c| c.status == zeron_doc::SessionCommandStatus::Applied)
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while prompts.lock().unwrap().len() < expected.len() + 1 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "burst delivery stalled"
        );
        let _ = harness.finish.send(());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut all = vec!["opening".to_owned()];
    all.extend(expected);
    assert_eq!(*prompts.lock().unwrap(), all);
    wait_for(
        || user_messages(&core) == all,
        "every message in the transcript",
    )
    .await;
    assert!(queue_texts(&core).is_empty());
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_text_waits_for_a_steerable_turn_even_with_legacy_policy() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .unwrap();
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "first turn",
    )
    .await;

    core.doc_host
        .queue_message(CHAT, "first queued", Vec::new())
        .unwrap();
    core.doc_host
        .queue_message_with_behavior(CHAT, "second queued", Vec::new(), false)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(queue_texts(&core), vec!["first queued", "second queued"]);
    assert_eq!(user_messages(&core), vec!["opening"]);

    harness.finish.send(()).unwrap();
    wait_for(
        || user_messages(&core).iter().any(|m| m == "first queued"),
        "first queued turn",
    )
    .await;
    assert_eq!(queue_texts(&core), vec!["second queued"]);
    assert!(!user_messages(&core).iter().any(|m| m == "second queued"));
    harness.finish.send(()).unwrap();
    wait_for(
        || user_messages(&core).iter().any(|m| m == "second queued"),
        "second queued turn",
    )
    .await;
    assert!(queue_texts(&core).is_empty());
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn held_policy_keeps_a_steerable_message_visible_until_steer_now() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    let client = zeron_rpc::memory_client(core.rpc_service());

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    let reply = client
        .call(
            zeron_rpc::methods::QUEUE_MESSAGE,
            serde_json::json!({
                "chatId": CHAT,
                "text": "hold this",
                "holdForTurnEnd": true,
            }),
        )
        .await
        .expect("queue held message");
    let id = reply["id"].as_str().expect("queue id").to_string();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(queue_texts(&core), vec!["hold this"]);
    assert!(!user_messages(&core).iter().any(|m| m == "hold this"));

    let reply = client
        .call(
            zeron_rpc::methods::STEER_QUEUED_MESSAGE_NOW,
            serde_json::json!({ "chatId": CHAT, "id": id }),
        )
        .await
        .expect("steer now");
    assert_eq!(reply["sent"], true);
    wait_for(
        || user_messages(&core).iter().any(|m| m == "hold this"),
        "the held message to steer",
    )
    .await;
    assert!(queue_texts(&core).is_empty());

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn steer_now_sends_a_turn_boundary_row_next() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;
    core.doc_host
        .queue_message(CHAT, "ordinary", Vec::new())
        .expect("queue ordinary message");
    let first = core
        .doc_host
        .queue_message(CHAT, "steered first", Vec::new())
        .expect("queue held message");
    let second = core
        .doc_host
        .queue_message(CHAT, "steered second", Vec::new())
        .expect("queue held message");

    assert!(core.doc_host.steer_queued_now(CHAT, &first).await.unwrap());
    assert!(core.doc_host.steer_queued_now(CHAT, &second).await.unwrap());
    assert_eq!(
        queue_texts(&core),
        vec!["steered first", "steered second", "ordinary"]
    );
    assert_eq!(user_messages(&core), vec!["opening".to_owned()]);
    assert_eq!(harness.requests.lock().unwrap().len(), 1);

    let _ = harness.finish.send(());
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "steered first"),
        "delivery at the turn end",
    )
    .await;
    assert_eq!(
        queue_texts(&core),
        vec!["steered second", "ordinary"],
        "one row per turn"
    );
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn steer_now_starts_the_next_turn_when_the_previous_turn_is_already_idle() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    let client = zeron_rpc::memory_client(core.rpc_service());
    let reply = client
        .call(
            zeron_rpc::methods::QUEUE_MESSAGE,
            serde_json::json!({
                "chatId": CHAT,
                "text": "after cancel",
                "holdForTurnEnd": true,
            }),
        )
        .await
        .expect("queue held message");
    let id = reply["id"].as_str().expect("queue id").to_string();

    core.doc_host
        .queue_command(CHAT, SessionCommandPayload::Interrupt { everything: None, restart_with: Vec::new() })
        .expect("queue interrupt");
    wait_for(
        || !core.sessions.turn_in_flight(CHAT),
        "the interrupted turn to settle",
    )
    .await;
    assert_eq!(queue_texts(&core), vec!["after cancel"]);

    assert!(
        core.doc_host
            .steer_queued_now(CHAT, &id)
            .await
            .expect("non-interrupting queue promotion")
    );
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "after cancel"),
        "the selected row to start the next turn",
    )
    .await;
    assert_eq!(
        user_message_id(&core, "after cancel").as_deref(),
        Some(id.as_str()),
        "promoting an idle queued row preserves its transcript identity"
    );
    assert!(queue_texts(&core).is_empty());

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_with_attachments_holds_even_for_a_steerable_agent() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    core.doc_host
        .queue_message(CHAT, "with a file", vec!["att-1".into()])
        .expect("queue attachment message");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        queue_texts(&core),
        vec!["with a file"],
        "a message carrying files must not be steered"
    );
    assert!(
        user_messages(&core)
            .iter()
            .all(|message| !message.contains("with a file")),
        "a held attachment row must not appear in the transcript before dispatch"
    );

    let _ = harness.finish.send(());
    wait_for(
        || {
            prompts.lock().unwrap().iter().any(|p| {
                p == "with a file\n\nAttached images (local files — open them to view):\n- att-1"
            })
        },
        "the held message to flush at turn end",
    )
    .await;
    assert!(
        user_messages(&core)
            .iter()
            .any(|message| message.contains("Attached images (local files")),
        "the transport trailer is materialized only when the queued row dispatches"
    );

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_now_interrupts_the_running_turn() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    let first = core
        .doc_host
        .queue_message(CHAT, "urgent", Vec::new())
        .expect("queue urgent");
    core.doc_host
        .queue_message(CHAT, "later", Vec::new())
        .expect("queue later");

    assert!(
        core.doc_host
            .send_queued_now(CHAT, &first)
            .await
            .expect("send now"),
        "send now takes the row"
    );
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "urgent"),
        "the urgent message to reach the agent",
    )
    .await;
    assert_eq!(
        queue_texts(&core),
        vec!["later"],
        "the rest of the queue is untouched"
    );

    assert!(
        !core
            .doc_host
            .send_queued_now(CHAT, &first)
            .await
            .expect("second send now")
    );

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editing_a_queued_message_to_empty_removes_it() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    let id = core
        .doc_host
        .queue_message(CHAT, "typo", Vec::new())
        .expect("queue typo");
    assert!(
        core.doc_host
            .update_queued_message(CHAT, &id, "fixed")
            .expect("edit")
    );
    assert_eq!(queue_texts(&core), vec!["fixed"]);

    assert!(
        core.doc_host
            .update_queued_message(CHAT, &id, "   ")
            .expect("empty edit")
    );
    assert!(
        queue_texts(&core).is_empty(),
        "emptying a queued message deletes it"
    );

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acknowledged_removal_cannot_materialize_after_turn_end() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    let id = core
        .doc_host
        .queue_message(CHAT, "cancelled", Vec::new())
        .expect("queue cancelled row");
    assert!(
        core.doc_host
            .remove_queued_message(CHAT, &id)
            .await
            .expect("host removal acknowledgement")
    );

    let _ = harness.finish.send(());
    let handle = core.doc_host.open(CHAT).expect("open chat doc");
    core.doc_host.drain_queue(&handle).await;

    assert!(queue_texts(&core).is_empty());
    assert!(
        !prompts.lock().unwrap().iter().any(|p| p == "cancelled"),
        "an acknowledged removal must never reach the harness"
    );
    assert!(
        !user_messages(&core).iter().any(|p| p == "cancelled"),
        "an acknowledged removal must never reach the transcript"
    );

    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_rpc_reorders_and_streams() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    let client = zeron_rpc::memory_client(core.rpc_service());

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;

    let mut rx = client
        .subscribe(
            zeron_rpc::methods::WATCH_QUEUE,
            serde_json::json!({ "chatId": CHAT }),
        )
        .await
        .expect("WatchQueue");
    let first = tokio::time::timeout(Duration::from_secs(1), rx.recv())
        .await
        .expect("first queue frame")
        .expect("stream open");
    assert_eq!(
        first["items"].as_array().map(Vec::len),
        Some(0),
        "the stream opens with the current queue"
    );

    for text in ["a", "b", "c"] {
        client
            .call(
                zeron_rpc::methods::QUEUE_MESSAGE,
                serde_json::json!({ "chatId": CHAT, "text": text }),
            )
            .await
            .expect("QueueMessage");
    }
    assert_eq!(queue_texts(&core), vec!["a", "b", "c"]);

    let last_id = core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_queue()
        .unwrap()
        .last()
        .unwrap()
        .id
        .clone();
    client
        .call(
            zeron_rpc::methods::MOVE_QUEUED_MESSAGE,
            serde_json::json!({ "chatId": CHAT, "id": last_id, "toIndex": 0 }),
        )
        .await
        .expect("MoveQueuedMessage");
    assert_eq!(queue_texts(&core), vec!["c", "a", "b"]);

    client
        .call(
            zeron_rpc::methods::REMOVE_QUEUED_MESSAGE,
            serde_json::json!({ "chatId": CHAT, "id": last_id }),
        )
        .await
        .expect("RemoveQueuedMessage");
    assert_eq!(queue_texts(&core), vec!["a", "b"]);

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_queue_delivery_is_rejected_off_host_without_taking_the_row() {
    let (core, harness, _prompts) = setup(SteeringMode::StepBoundary).await;
    core.workspace
        .set_chat_host(CHAT, "device-remote")
        .expect("move chat host");
    let id = core
        .doc_host
        .queue_message_with_behavior(CHAT, "remote-only", Vec::new(), true)
        .expect("queue held row");

    let send_error = core
        .doc_host
        .send_queued_now(CHAT, &id)
        .await
        .expect_err("non-host send-now must fail");
    assert!(send_error.to_string().contains("does not host chat"));
    assert_eq!(queue_texts(&core), vec!["remote-only"]);

    let steer_error = core
        .doc_host
        .steer_queued_now(CHAT, &id)
        .await
        .expect_err("non-host steer-now must fail");
    assert!(steer_error.to_string().contains("does not host chat"));

    let remove_error = core
        .doc_host
        .remove_queued_message(CHAT, &id)
        .await
        .expect_err("non-host removal must fail");
    assert!(remove_error.to_string().contains("does not host chat"));
    assert_eq!(queue_texts(&core), vec!["remote-only"]);

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_drains_release_one_message() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    let handle = core.doc_host.open(CHAT).expect("open chat");

    for text in ["first", "second", "third"] {
        core.doc_host
            .queue_message(CHAT, text, Vec::new())
            .expect("queue");
    }

    tokio::join!(
        core.doc_host.drain_queue(&handle),
        core.doc_host.drain_queue(&handle),
        core.doc_host.drain_queue(&handle),
    );

    wait_for(
        || !prompts.lock().unwrap().is_empty(),
        "the released message to reach the agent",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        queue_texts(&core),
        vec!["second", "third"],
        "one drain released the head; the others found a busy agent"
    );
    assert_eq!(
        prompts.lock().unwrap().clone(),
        vec!["first".to_string()],
        "the agent was handed exactly one prompt"
    );

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_holds_while_the_agent_waits_on_a_question() {
    let (core, harness, prompts) = setup_asking(SteeringMode::TurnBoundary).await;

    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "the first turn to start",
    )
    .await;
    wait_for(
        || {
            core.sessions
                .session_status(CHAT)
                .is_some_and(|s| s.status == zeron_proto::SessionStatus::AwaitingInput)
        },
        "the agent to park on its question",
    )
    .await;

    core.doc_host
        .queue_message(CHAT, "follow-up", Vec::new())
        .expect("queue follow-up");
    tokio::time::sleep(Duration::from_millis(150)).await;

    assert_eq!(
        queue_texts(&core),
        vec!["follow-up"],
        "the follow-up waits for the question to be answered"
    );
    assert!(
        !prompts.lock().unwrap().iter().any(|p| p == "follow-up"),
        "no fresh turn started under the parked question"
    );

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_acquired_edit_blocks_turn_end_and_commit_sends_the_new_text() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "opening turn",
    )
    .await;
    let id = core
        .doc_host
        .queue_message(CHAT, "old text", Vec::new())
        .expect("queue editable row");

    let BeginQueueEditOutcome::Acquired {
        lease_id,
        base_text_hash,
        ..
    } = core
        .doc_host
        .begin_queued_message_edit(CHAT, &id, "phone", "view-1")
        .await
        .expect("begin edit")
    else {
        panic!("edit must be acquired");
    };
    let _ = harness.finish.send(());
    wait_for(
        || !core.sessions.turn_in_flight(CHAT),
        "opening turn to end",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(queue_texts(&core), vec!["old text"]);
    assert!(!prompts.lock().unwrap().iter().any(|p| p == "old text"));
    assert!(core.doc_host.send_queued_now(CHAT, &id).await.is_err());

    assert!(matches!(
        core.doc_host
            .finish_queued_message_edit(
                CHAT,
                &id,
                &lease_id,
                FinishQueueEditAction::Commit,
                Some("new text"),
                Some(&base_text_hash),
            )
            .await
            .expect("finish edit"),
        FinishQueueEditOutcome::Committed
    ));
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "new text"),
        "edited row to dispatch",
    )
    .await;
    assert!(!prompts.lock().unwrap().iter().any(|p| p == "old text"));

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_editor_asking_again_takes_its_own_lease_over() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "opening turn",
    )
    .await;
    let id = core
        .doc_host
        .queue_message(CHAT, "mine", Vec::new())
        .expect("queue row");

    let BeginQueueEditOutcome::Acquired {
        lease_id: first, ..
    } = core
        .doc_host
        .begin_queued_message_edit(CHAT, &id, "laptop", "window-1")
        .await
        .expect("first begin")
    else {
        panic!("first edit must be acquired");
    };
    let again = core
        .doc_host
        .begin_queued_message_edit(CHAT, &id, "laptop", "window-1")
        .await
        .expect("second begin");
    let BeginQueueEditOutcome::Acquired {
        lease_id: second,
        text,
        ..
    } = again
    else {
        panic!("the same editor must get its own lease back, got {again:?}");
    };
    assert_ne!(first, second, "a fresh lease generation");
    assert_eq!(text, "mine");

    for (device, instance) in [("laptop", "window-2"), ("phone", "window-1")] {
        let outcome = core
            .doc_host
            .begin_queued_message_edit(CHAT, &id, device, instance)
            .await
            .expect("other begin");
        assert!(
            matches!(&outcome, BeginQueueEditOutcome::Locked { owner_device_id, .. } if owner_device_id == "laptop"),
            "{device}/{instance} must be locked out, got {outcome:?}"
        );
    }

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_one_editor_wins_and_an_expired_edit_requires_review() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "opening turn",
    )
    .await;
    let id = core
        .doc_host
        .queue_message(CHAT, "review me", Vec::new())
        .expect("queue row");

    let (a, b) = tokio::join!(
        core.doc_host
            .begin_queued_message_edit(CHAT, &id, "a", "view-a"),
        core.doc_host
            .begin_queued_message_edit(CHAT, &id, "b", "view-b"),
    );
    let outcomes = [a.unwrap(), b.unwrap()];
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, BeginQueueEditOutcome::Acquired { .. }))
            .count(),
        1
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, BeginQueueEditOutcome::Locked { .. }))
            .count(),
        1
    );

    let row = core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_queue()
        .unwrap()[0]
        .clone();
    let QueueDeliveryGate::Editing {
        lease_id,
        owner_device_id,
        base_text_hash,
        ..
    } = row.delivery_gate.unwrap()
    else {
        panic!("editing gate expected");
    };
    core.doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .set_queued_delivery_gate(
            &id,
            Some(&QueueDeliveryGate::Editing {
                lease_id,
                owner_device_id,
                owner_instance_id: "expired".into(),
                acquired_at_ms: 0,
                expires_at_ms: 0,
                base_text_hash,
            }),
        )
        .unwrap();
    let _ = harness.finish.send(());
    wait_for(
        || {
            core.doc_host
                .open(CHAT)
                .unwrap()
                .doc()
                .read_queue()
                .unwrap()
                .first()
                .is_some_and(|row| {
                    matches!(
                        row.delivery_gate,
                        Some(QueueDeliveryGate::ReviewRequired { .. })
                    )
                })
        },
        "expired edit to require review",
    )
    .await;
    assert!(!prompts.lock().unwrap().iter().any(|p| p == "review me"));

    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn protected_edit_rpc_round_trips_its_camel_case_protocol() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "opening turn",
    )
    .await;
    let id = core
        .doc_host
        .queue_message(CHAT, "rpc edit", Vec::new())
        .expect("queue row");
    let client = zeron_rpc::memory_client(core.rpc_service());
    let begin = client
        .call(
            zeron_rpc::methods::BEGIN_QUEUED_MESSAGE_EDIT,
            serde_json::json!({
                "chatId": CHAT,
                "id": id,
                "editorDeviceId": "phone",
                "editorInstanceId": "view-1",
            }),
        )
        .await
        .expect("begin edit rpc");
    assert_eq!(begin["outcome"], "acquired");
    assert!(begin["baseTextHash"].as_str().is_some());

    let finish = client
        .call(
            zeron_rpc::methods::FINISH_QUEUED_MESSAGE_EDIT,
            serde_json::json!({
                "chatId": CHAT,
                "id": id,
                "leaseId": begin["leaseId"],
                "action": "commit",
                "text": "rpc revised",
                "expectedTextHash": begin["baseTextHash"],
            }),
        )
        .await
        .expect("finish edit rpc");
    assert_eq!(finish["outcome"], "committed");
    assert_eq!(queue_texts(&core), vec!["rpc revised"]);

    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn composer_edit_commits_attachments_in_place_and_cancel_preserves_them() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .unwrap();
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "opening"),
        "opening turn",
    )
    .await;
    core.doc_host
        .queue_message(CHAT, "before", Vec::new())
        .unwrap();
    let id = core
        .doc_host
        .queue_message(CHAT, "original", vec!["old.png".into()])
        .unwrap();
    core.doc_host
        .queue_message(CHAT, "after", Vec::new())
        .unwrap();
    let BeginQueueEditOutcome::Acquired {
        lease_id,
        base_text_hash,
        attachments,
        ..
    } = core
        .doc_host
        .begin_queued_message_edit(CHAT, &id, "desktop", "composer")
        .await
        .unwrap()
    else {
        panic!("edit must be acquired");
    };
    assert_eq!(attachments, vec!["old.png"]);
    let paths = vec!["new.png".to_string()];
    assert!(matches!(
        core.doc_host
            .finish_queued_message_edit_with_attachments(
                CHAT,
                &id,
                &lease_id,
                FinishQueueEditAction::Commit,
                Some("revised"),
                Some(&base_text_hash),
                Some(&paths),
            )
            .await
            .unwrap(),
        FinishQueueEditOutcome::Committed
    ));
    assert_eq!(queue_texts(&core), vec!["before", "revised", "after"]);
    let BeginQueueEditOutcome::Acquired {
        lease_id,
        attachments,
        ..
    } = core
        .doc_host
        .begin_queued_message_edit(CHAT, &id, "desktop", "composer")
        .await
        .unwrap()
    else {
        panic!("second edit must be acquired");
    };
    assert_eq!(attachments, paths);
    assert!(matches!(
        core.doc_host
            .finish_queued_message_edit_with_attachments(
                CHAT,
                &id,
                &lease_id,
                FinishQueueEditAction::Cancel,
                None,
                None,
                Some(&[]),
            )
            .await
            .unwrap(),
        FinishQueueEditOutcome::Cancelled
    ));
    let BeginQueueEditOutcome::Acquired { attachments, .. } = core
        .doc_host
        .begin_queued_message_edit(CHAT, &id, "desktop", "composer")
        .await
        .unwrap()
    else {
        panic!("cancel must release the lease");
    };
    assert_eq!(attachments, paths);
    assert_eq!(queue_texts(&core), vec!["before", "revised", "after"]);
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_queue_dispatch_stays_paused_until_explicit_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let (harness, prompts) = HeldHarness::new(SteeringMode::TurnBoundary);
    let core = assemble_at(tmp.path(), harness.clone());
    let handle = core.doc_host.open(CHAT).unwrap();
    let id = core
        .doc_host
        .queue_message(CHAT, "recover me", Vec::new())
        .unwrap();
    core.doc_host.drain_queue(&handle).await;
    let version = handle.doc().doc().oplog_vv();
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(handle.doc().doc().oplog_vv(), version);
    assert_eq!(queue_texts(&core), vec!["recover me"]);
    assert!(prompts.lock().unwrap().is_empty());
    create_chat(&core).await;
    core.doc_host.drain_queue(&handle).await;
    assert_eq!(queue_texts(&core), vec!["recover me"]);
    assert!(core.doc_host.send_queued_now(CHAT, &id).await.unwrap());
    wait_for(|| prompts.lock().unwrap().len() == 1, "explicit recovery").await;
    assert_eq!(user_message_id(&core, "recover me"), Some(id));
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_turn_uses_current_config_at_turn_end_and_send_now() {
    for send_now in [false, true] {
        let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
        let mut config = zeron_proto::ChatConfig {
            harness: HarnessId::Mock,
            model: Some("old-model".into()),
            reasoning: Some(ReasoningLevel::Medium),
            unrecognized_reasoning: None,
            unrecognized_sandbox: None,
            model_options: Default::default(),
            sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
            access: Default::default(),
            plan: false,
        };
        core.workspace.set_chat_config(CHAT, &config).unwrap();
        core.doc_host
            .queue_message(CHAT, "opening", Vec::new())
            .unwrap();
        wait_for(|| prompts.lock().unwrap().len() == 1, "first turn").await;
        config.model = Some("new-model".into());
        config.reasoning = None;
        config
            .model_options
            .insert("contextWindow".into(), serde_json::json!("1m"));
        core.workspace.set_chat_config(CHAT, &config).unwrap();
        let id = core
            .doc_host
            .queue_message(CHAT, "follow-up", Vec::new())
            .unwrap();
        if send_now {
            assert!(core.doc_host.send_queued_now(CHAT, &id).await.unwrap());
        } else {
            let _ = harness.finish.send(());
        }
        wait_for(|| prompts.lock().unwrap().len() == 2, "queued turn").await;
        {
            let requests = harness.requests.lock().unwrap();
            assert_eq!(requests[0].model.as_deref(), Some("old-model"));
            assert_eq!(requests[1].model, config.model);
            assert_eq!(requests[1].reasoning, config.reasoning);
            assert_eq!(requests[1].model_options, config.model_options);
        }
        let _ = harness.finish.send(());
        core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_completion_markers_distinguish_normal_turns_from_interrupts() {
    for send_now in [false, true] {
        let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
        core.doc_host
            .queue_message(CHAT, "opening", Vec::new())
            .unwrap();
        wait_for(|| prompts.lock().unwrap().len() == 1, "opening turn").await;
        let id = core
            .doc_host
            .queue_message(CHAT, "follow-up", Vec::new())
            .unwrap();
        let completion = || {
            core.sessions
                .session_status(CHAT)
                .and_then(|s| s.last_completed_turn)
        };
        assert_eq!(completion(), None);
        if send_now {
            assert!(core.doc_host.send_queued_now(CHAT, &id).await.unwrap());
        } else {
            harness.finish.send(()).unwrap();
        }
        wait_for(|| prompts.lock().unwrap().len() == 2, "follow-up turn").await;
        let first_completion = completion();
        assert_eq!(
            first_completion.is_some(),
            !send_now,
            "only a naturally completed predecessor should notify"
        );
        harness.finish.send(()).unwrap();
        wait_for(
            || completion().is_some() && completion() != first_completion,
            "follow-up completion marker",
        )
        .await;
        core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_update_does_not_stall_another_chats_queue_flush() {
    const OTHER: &str = "chat-queue-other";
    let tmp = tempfile::tempdir().unwrap();
    let (updating, updating_prompts) =
        HeldHarness::build_as(HarnessId::ClaudeCode, SteeringMode::TurnBoundary, false);
    let (other, other_prompts) =
        HeldHarness::build_as(HarnessId::Codex, SteeringMode::TurnBoundary, false);
    let registry = Arc::new(HarnessRegistry::new());
    registry.register(updating.clone());
    registry.register(other.clone());
    let core = EngineCore::assemble(
        &tmp.path().join("data"),
        registry.clone(),
        HarnessId::ClaudeCode,
        None,
    )
    .expect("engine core assembles");
    create_chat(&core).await;
    let client = zeron_rpc::memory_client(core.rpc_service());
    client
        .call(
            zeron_rpc::methods::MUTATE,
            serde_json::json!({
                "op": "createChat",
                "chatId": OTHER,
                "deviceId": core.device_id,
                "config": { "harness": "codex", "model": null, "reasoning": null, "sandbox": "workspace-write" },
            }),
        )
        .await
        .expect("createChat");
    core.workspace
        .rename_chat(OTHER, "Pre-titled")
        .expect("rename chat");

    for (chat, prompts) in [(CHAT, &updating_prompts), (OTHER, &other_prompts)] {
        core.doc_host
            .queue_message(chat, "opening", Vec::new())
            .expect("queue opening");
        wait_for(
            || prompts.lock().unwrap().iter().any(|p| p == "opening"),
            "each chat's first turn to start",
        )
        .await;
        core.doc_host
            .queue_message(chat, "next", Vec::new())
            .expect("queue follow-up");
    }

    let other_claude_run = registry.execution_lease(HarnessId::ClaudeCode).await;
    registry.begin_update(HarnessId::ClaudeCode);
    let writer = tokio::spawn({
        let registry = registry.clone();
        async move { registry.update_lease(HarnessId::ClaudeCode).await }
    });

    let _ = updating.finish.send(());
    wait_for(
        || {
            core.doc_host
                .open(CHAT)
                .unwrap()
                .doc()
                .read_queue()
                .unwrap()
                .is_empty()
        },
        "the updating chat's row to leave the queue",
    )
    .await;
    let _ = other.finish.send(());
    wait_for(
        || other_prompts.lock().unwrap().iter().any(|p| p == "next"),
        "the unrelated chat's held row to flush while the update is pending",
    )
    .await;
    assert!(registry.update_pending(HarnessId::ClaudeCode));
    assert!(
        !updating_prompts.lock().unwrap().iter().any(|p| p == "next"),
        "the updating agent must not start a turn before its update"
    );

    drop(other_claude_run);
    drop(
        tokio::time::timeout(Duration::from_secs(5), writer)
            .await
            .expect("update acquires its gate once runs are idle")
            .unwrap(),
    );
    registry.end_update(HarnessId::ClaudeCode);
    wait_for(
        || updating_prompts.lock().unwrap().iter().any(|p| p == "next"),
        "the held Claude turn to start after the update",
    )
    .await;
    let _ = updating.finish.send(());
    let _ = other.finish.send(());
    core.shutdown().await;
}

fn run_like_the_live_turn(core: &EngineCore, message_id: &str, prompt: &str) {
    let mut request = core
        .sessions
        .last_request(CHAT)
        .expect("a live turn has a request");
    request.prompt = prompt.into();
    core.doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                message_id: message_id.into(),
                request,
            },
        )
        .expect("queue run command");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_during_a_turn_boundary_turn_waits_for_the_turn_end() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(|| prompts.lock().unwrap().len() == 1, "opening turn").await;

    run_like_the_live_turn(&core, "m-1", "sent mid-turn 1");
    run_like_the_live_turn(&core, "m-2", "sent mid-turn 2");
    wait_for(
        || queue_texts(&core) == vec!["sent mid-turn 1", "sent mid-turn 2"],
        "both sends to wait in the queue",
    )
    .await;
    assert_eq!(user_messages(&core), vec!["opening".to_owned()]);
    assert_eq!(prompts.lock().unwrap().len(), 1);
    assert_eq!(harness.requests.lock().unwrap().len(), 1);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while prompts.lock().unwrap().len() < 3 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "sends never delivered"
        );
        let _ = harness.finish.send(());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        *prompts.lock().unwrap(),
        vec!["opening", "sent mid-turn 1", "sent mid-turn 2"]
    );
    wait_for(
        || user_messages(&core) == vec!["opening", "sent mid-turn 1", "sent mid-turn 2"],
        "each send in the transcript at delivery",
    )
    .await;
    assert_eq!(
        user_message_id(&core, "sent mid-turn 1").as_deref(),
        Some("m-1")
    );
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_issued_before_the_running_turn_started_is_the_next_turn_not_a_steer() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(|| prompts.lock().unwrap().len() == 1, "the opening turn").await;
    let template = core.sessions.last_request(CHAT).expect("a request");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while core.sessions.turn_in_flight(CHAT) {
        assert!(tokio::time::Instant::now() < deadline, "the opening turn never ended");
        let _ = harness.finish.send(());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let sent = |id: &str, prompt: &str, ago_ms: i64| {
        let mut request = template.clone();
        request.prompt = prompt.into();
        let issued_at = chrono::Utc::now().timestamp_millis() - ago_ms;
        zeron_doc::SessionCommandEntry {
            id: format!("cmd-{id}"),
            payload: SessionCommandPayload::Run {
                message_id: format!("m-{id}"),
                request,
            },
            issued_by: "phone".into(),
            issued_at,
            based_on: None,
            expires_at: Some(issued_at + 3_600_000),
            status: zeron_doc::SessionCommandStatus::Pending,
            resolution: None,
        }
    };
    let doc = core.doc_host.open(CHAT).unwrap();
    doc.doc()
        .queue_command(&sent("first", "first, sent while away", 60_000))
        .unwrap();
    doc.doc()
        .queue_command(&sent("second", "second, sent while away", 58_000))
        .unwrap();
    core.doc_host.enqueue_wakeup(CHAT).expect("wake the host");
    wait_for(
        || queue_texts(&core) == vec!["second, sent while away"],
        "the second to wait for the first turn",
    )
    .await;
    assert_eq!(
        *prompts.lock().unwrap(),
        vec!["opening", "first, sent while away"],
        "the second was steered into the first turn"
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while prompts.lock().unwrap().len() < 3 {
        assert!(tokio::time::Instant::now() < deadline, "the second never ran");
        let _ = harness.finish.send(());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        *prompts.lock().unwrap(),
        vec!["opening", "first, sent while away", "second, sent while away"]
    );
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_during_a_mid_turn_steerable_turn_steers_it_immediately() {
    let (core, harness, prompts) = setup(SteeringMode::StepBoundary).await;
    core.doc_host
        .queue_message(CHAT, "opening", Vec::new())
        .expect("queue opening");
    wait_for(|| prompts.lock().unwrap().len() == 1, "opening turn").await;

    run_like_the_live_turn(&core, "m-1", "steer me");
    wait_for(
        || prompts.lock().unwrap().iter().any(|p| p == "steer me"),
        "mid-turn delivery",
    )
    .await;
    assert!(queue_texts(&core).is_empty());
    assert_eq!(user_messages(&core), vec!["opening", "steer me"]);
    assert_eq!(harness.requests.lock().unwrap().len(), 1);
    let _ = harness.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_reaches_the_agent_while_the_open_chats_publish_is_held() {
    let (core, harness, prompts) = setup(SteeringMode::TurnBoundary).await;
    let handle = core.doc_host.open(CHAT).unwrap();
    let watch = handle.watch_messages();
    {
        let held = watch.borrow();
        let doc_host = core.doc_host.clone();
        let queued = tokio::task::spawn_blocking(move || {
            doc_host.queue_message(CHAT, "sent while publishing", Vec::new())
        });
        wait_for(
            || prompts.lock().unwrap().iter().any(|p| p == "sent while publishing"),
            "the send to reach the agent while the publish is held",
        )
        .await;
        drop(held);
        queued.await.unwrap().expect("queue message");
    }
    wait_for(
        || {
            watch.borrow().entries.iter().any(|e| {
                e.role == MessageRole::User
                    && e.parts.iter().any(|part| {
                        matches!(part, MessagePart::Text { text, .. } if text == "sent while publishing")
                    })
            })
        },
        "the publish to land once released",
    )
    .await;
    let _ = harness.finish.send(());
    core.shutdown().await;
}

async fn setup_two_providers() -> (
    EngineCore,
    Arc<HeldHarness>,
    Arc<Mutex<Vec<String>>>,
    Arc<HeldHarness>,
    Arc<Mutex<Vec<String>>>,
) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.keep();
    let (codex, codex_prompts) =
        HeldHarness::build_as(HarnessId::Codex, SteeringMode::StepBoundary, false);
    let (ag, ag_prompts) =
        HeldHarness::build_as(HarnessId::Antigravity, SteeringMode::TurnBoundary, false);
    let registry = HarnessRegistry::new();
    registry.register(codex.clone());
    registry.register(ag.clone());
    let core = EngineCore::assemble(&path.join("data"), Arc::new(registry), HarnessId::Codex, None)
        .expect("engine core assembles");
    core.sessions.set_no_ipc_port();
    create_chat(&core).await;
    core.workspace
        .set_chat_config(
            CHAT,
            &zeron_proto::ChatConfig {
                harness: HarnessId::Codex,
                model: Some("gpt-5.4".into()),
                reasoning: Some(ReasoningLevel::Medium),
                unrecognized_reasoning: None,
                unrecognized_sandbox: None,
                model_options: serde_json::Map::new(),
                sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
                access: zeron_proto::AccessMode::FullAccess,
                plan: false,
            },
        )
        .expect("set initial codex config");
    (core, codex, codex_prompts, ag, ag_prompts)
}

fn switch_seams(core: &EngineCore) -> Vec<(Option<String>, Option<String>)> {
    core.doc_host
        .open(CHAT)
        .ok()
        .and_then(|h| h.doc().read_entries().ok())
        .unwrap_or_default()
        .into_iter()
        .flat_map(|e| e.parts)
        .filter_map(|p| match p {
            MessagePart::Switch {
                from_harness,
                to_harness,
                ..
            } => Some((from_harness, to_harness)),
            _ => None,
        })
        .collect()
}

fn antigravity_config() -> zeron_proto::ChatConfig {
    zeron_proto::ChatConfig {
        harness: HarnessId::Antigravity,
        model: Some("gemini-4-neon".into()),
        reasoning: None,
        unrecognized_reasoning: None,
        unrecognized_sandbox: None,
        model_options: serde_json::Map::new(),
        sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
        access: zeron_proto::AccessMode::FullAccess,
        plan: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_provider_switch_drains_onto_new_provider_with_switch_seam() {
    let (core, codex, codex_prompts, ag, ag_prompts) = setup_two_providers().await;

    core.doc_host
        .queue_message(CHAT, "opening on codex", Vec::new())
        .expect("queue opening");
    wait_for(
        || codex_prompts.lock().unwrap().iter().any(|p| p == "opening on codex"),
        "opening turn on codex",
    )
    .await;

    let switched_id = core
        .doc_host
        .queue_message_with_config(
            CHAT,
            "try neon next",
            Vec::new(),
            true,
            Vec::new(),
            Some(antigravity_config()),
        )
        .expect("queue switched message");
    assert_eq!(queue_texts(&core), vec!["try neon next"]);

    let _ = codex.finish.send(());
    wait_for(
        || ag_prompts.lock().unwrap().iter().any(|p| p.contains("try neon next")),
        "queued switch message to dispatch on antigravity",
    )
    .await;

    assert_eq!(
        codex_prompts.lock().unwrap().as_slice(),
        &["opening on codex"],
        "codex must never receive the antigravity-targeted queued message"
    );
    assert_eq!(
        user_message_id(&core, "try neon next").as_deref(),
        Some(switched_id.as_str())
    );
    assert_eq!(
        switch_seams(&core),
        vec![(Some("codex".into()), Some("antigravity".into()))],
        "switch seam must be written before the switched queued message"
    );
    wait_for(
        || {
            core.workspace
                .chat_config(CHAT)
                .is_some_and(|c| c.harness == HarnessId::Antigravity && c.model.as_deref() == Some("gemini-4-neon"))
        },
        "chat config to update to antigravity",
    )
    .await;

    let _ = ag.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn send_queued_now_with_provider_switch_interrupts_and_switches() {
    let (core, codex, codex_prompts, ag, ag_prompts) = setup_two_providers().await;

    core.doc_host
        .queue_message(CHAT, "opening on codex", Vec::new())
        .expect("queue opening");
    wait_for(
        || codex_prompts.lock().unwrap().iter().any(|p| p == "opening on codex"),
        "opening turn on codex",
    )
    .await;

    let switched_id = core
        .doc_host
        .queue_message_with_config(
            CHAT,
            "interrupt with neon",
            Vec::new(),
            true,
            Vec::new(),
            Some(antigravity_config()),
        )
        .expect("queue switched message");

    assert!(
        core.doc_host
            .send_queued_now(CHAT, &switched_id)
            .await
            .expect("send_queued_now")
    );

    wait_for(
        || ag_prompts.lock().unwrap().iter().any(|p| p.contains("interrupt with neon")),
        "switched message to run on antigravity after interrupt",
    )
    .await;
    assert_eq!(
        codex_prompts.lock().unwrap().as_slice(),
        &["opening on codex"]
    );
    assert_eq!(
        switch_seams(&core),
        vec![(Some("codex".into()), Some("antigravity".into()))]
    );
    let entries = core
        .doc_host
        .open(CHAT)
        .expect("open chat")
        .doc()
        .read_entries()
        .expect("read entries");
    let opening_ix = entries
        .iter()
        .position(|e| {
            e.role == zeron_doc::MessageRole::User
                && e.parts
                    .iter()
                    .any(|p| matches!(p, MessagePart::Text { text, .. } if text == "opening on codex"))
        })
        .expect("opening user message");
    let switch_ix = entries
        .iter()
        .position(|e| e.parts.iter().any(|p| matches!(p, MessagePart::Switch { .. })))
        .expect("switch seam");
    let switched_ix = entries
        .iter()
        .position(|e| e.id == switched_id)
        .expect("switched user message");
    assert!(
        opening_ix < switch_ix && switch_ix + 1 == switched_ix,
        "switch seam must sit after Codex's interrupted prompt ({opening_ix}) and directly above the switched prompt ({switched_ix}), got switch at {switch_ix}: {entries:#?}"
    );
    assert_eq!(
        core.workspace.chat_config(CHAT).map(|c| c.harness),
        Some(HarnessId::Antigravity)
    );

    let _ = codex.finish.send(());
    let _ = ag.finish.send(());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn steer_queued_now_with_provider_switch_never_steers_into_old_provider() {
    let (core, codex, codex_prompts, ag, ag_prompts) = setup_two_providers().await;

    core.doc_host
        .queue_message(CHAT, "opening on codex", Vec::new())
        .expect("queue opening");
    wait_for(
        || codex_prompts.lock().unwrap().iter().any(|p| p == "opening on codex"),
        "opening turn on codex",
    )
    .await;

    let switched_id = core
        .doc_host
        .queue_message_with_config(
            CHAT,
            "do not feed codex",
            Vec::new(),
            true,
            Vec::new(),
            Some(antigravity_config()),
        )
        .expect("queue switched message");

    assert!(
        core.doc_host
            .steer_queued_now(CHAT, &switched_id)
            .await
            .expect("steer_queued_now")
    );
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(
        codex_prompts.lock().unwrap().as_slice(),
        &["opening on codex"]
    );
    assert_eq!(queue_texts(&core), vec!["do not feed codex"]);

    let _ = codex.finish.send(());
    wait_for(
        || ag_prompts.lock().unwrap().iter().any(|p| p.contains("do not feed codex")),
        "deferred switched row to run on antigravity",
    )
    .await;
    assert_eq!(
        switch_seams(&core),
        vec![(Some("codex".into()), Some("antigravity".into()))]
    );

    let _ = ag.finish.send(());
    core.shutdown().await;
}
