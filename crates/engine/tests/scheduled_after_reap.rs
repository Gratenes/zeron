use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, SteeringMode, ToolCall};

const CHAT: &str = "chat-scheduled-after-reap";

fn init_env() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe { std::env::set_var("ZERON_SESSION_IDLE_MS", "300") });
}

#[derive(Default)]
struct Ledger {
    spawns: AtomicUsize,
    exits: AtomicUsize,
    prompts: Mutex<Vec<String>>,
    log: Mutex<Vec<String>>,
}

struct Agent(Arc<Ledger>);

struct Exit(Arc<Ledger>);

impl Drop for Exit {
    fn drop(&mut self) {
        self.0.exits.fetch_add(1, Ordering::SeqCst);
        self.0.log.lock().unwrap().push("exited".into());
    }
}

#[async_trait]
impl Harness for Agent {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Agent"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    fn stops_when_idle(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: zeron_proto::RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let ledger = self.0.clone();
        ledger.spawns.fetch_add(1, Ordering::SeqCst);
        ledger.log.lock().unwrap().push("spawn".into());
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        tokio::spawn(async move {
            let _exit = Exit(ledger.clone());
            let answer = |prompt: String| {
                let tx = tx.clone();
                let ledger = ledger.clone();
                async move {
                    ledger.prompts.lock().unwrap().push(prompt.clone());
                    ledger.log.lock().unwrap().push(format!("prompt {}", prompt.lines().last().unwrap_or_default()));
                    let wakeup = [
                        AgentEvent::ToolCall {
                            id: "w".into(),
                            call: ToolCall::Unknown {
                                name: "ScheduleWakeup".into(),
                                input: Some(serde_json::json!({ "delaySeconds": 3600 })),
                            },
                        },
                        AgentEvent::ToolResult {
                            id: "w".into(),
                            is_error: false,
                            output: Some("Scheduled".into()),
                            diff: None,
                            preview_paths: Vec::new(),
                            image_payloads: Vec::new(),
                            exit_code: None,
                        },
                    ];
                    let events = prompt
                        .contains("wake me")
                        .then_some(wakeup)
                        .into_iter()
                        .flatten()
                        .chain([
                            AgentEvent::TextDelta { text: format!("on it: {prompt}") },
                            AgentEvent::Done {
                                status: DoneStatus::Completed,
                                result: None,
                                error: None,
                                session_id: Some("provider-session".into()),
                            },
                        ]);
                    for event in events {
                        if tx.send(Ok(event)).await.is_err() {
                            return false;
                        }
                    }
                    true
                }
            };
            let _ = tx
                .send(Ok(AgentEvent::SessionStarted {
                    harness: HarnessId::Mock,
                    model: "agent".into(),
                    tools: vec![],
                    cwd: request.cwd.clone(),
                    session_id: "provider-session".into(),
                    assistant_message_id: "a0".into(),
                }))
                .await;
            if !answer(request.prompt.clone()).await {
                return;
            }
            loop {
                tokio::select! {
                    _ = controls.interrupt.cancelled() => {
                        let _ = tx.send(Ok(AgentEvent::Done {
                            status: DoneStatus::Interrupted, result: None, error: None, session_id: None,
                        })).await;
                        return;
                    }
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        if !answer(steer.prompt).await {
                            return;
                        }
                    }
                }
            }
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) }).boxed())
    }
}

fn assemble(dir: &std::path::Path, ledger: Arc<Ledger>) -> EngineCore {
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(Agent(ledger)));
    let core = EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None).unwrap();
    core.sessions.set_no_ipc_port();
    core
}

async fn wait_for(mut predicate: impl FnMut() -> bool, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while !predicate() {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn schedule(core: &EngineCore, text: &str, in_ms: i64) {
    let client = zeron_rpc::memory_client(core.rpc_service());
    client
        .call(
            zeron_rpc::methods::MUTATE,
            serde_json::json!({ "op": "createChat", "chatId": CHAT, "deviceId": core.device_id }),
        )
        .await
        .ok();
    client
        .call(
            zeron_rpc::methods::MUTATE,
            serde_json::json!({
                "op": "createSchedule", "chatId": CHAT, "text": text, "createdBy": CHAT,
                "fireAt": chrono::Utc::now().timestamp_millis() + in_ms,
            }),
        )
        .await
        .unwrap();
}

fn prompted(ledger: &Ledger, text: &str) -> bool {
    ledger.prompts.lock().unwrap().iter().any(|p| p.contains("[Scheduled message") && p.contains(text))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scheduled_message_starts_a_turn_after_the_idle_reaper_stopped_the_agent() {
    init_env();
    let dir = tempfile::tempdir().unwrap();
    let ledger = Arc::new(Ledger::default());
    let core = assemble(dir.path(), ledger.clone());
    schedule(&core, "first, to start the chat", 200).await;
    let scheduler = zeron_engine::scheduler::spawn(core.workspace.clone(), core.doc_host.clone(), Duration::from_secs(3600));
    wait_for(|| prompted(&ledger, "first, to start the chat"), "the first scheduled turn").await;

    schedule(&core, "check the deploy", 3_000).await;
    wait_for(|| ledger.exits.load(Ordering::SeqCst) == 1, "the idle reaper to stop the agent").await;
    assert_eq!(ledger.spawns.load(Ordering::SeqCst), 1);
    assert!(!prompted(&ledger, "check the deploy"), "not before its time");

    wait_for(|| prompted(&ledger, "check the deploy"), "the scheduled message after the reap").await;
    assert_eq!(
        ledger.log.lock().unwrap()[..5],
        ["spawn", "prompt first, to start the chat", "exited", "spawn", "prompt check the deploy"],
        "a fresh agent process took it after the reaped one"
    );
    scheduler.abort();
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scheduled_message_survives_the_agent_and_the_engine_restarting_where_an_in_process_wakeup_does_not() {
    init_env();
    let dir = tempfile::tempdir().unwrap();
    let first = Arc::new(Ledger::default());
    {
        let core = assemble(dir.path(), first.clone());
        schedule(&core, "wake me in an hour", 100).await;
        let scheduler = zeron_engine::scheduler::spawn(core.workspace.clone(), core.doc_host.clone(), Duration::from_secs(3600));
        wait_for(|| prompted(&first, "wake me in an hour"), "the turn that sets an in-process wakeup").await;
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(first.exits.load(Ordering::SeqCst), 0, "the reaper holds an agent with a pending ScheduleWakeup");
        schedule(&core, "the engine's copy of the wakeup", 2_000).await;
        scheduler.abort();
        core.shutdown().await;
    }
    assert_eq!(first.exits.load(Ordering::SeqCst), 1, "shutting the engine down ends the agent and its timer");

    let second = Arc::new(Ledger::default());
    let core = assemble(dir.path(), second.clone());
    let scheduler = zeron_engine::scheduler::spawn(core.workspace.clone(), core.doc_host.clone(), Duration::from_secs(3600));
    wait_for(|| prompted(&second, "the engine's copy of the wakeup"), "the scheduled message after the restart").await;
    assert_eq!(second.spawns.load(Ordering::SeqCst), 1);
    scheduler.abort();
    core.shutdown().await;
}
