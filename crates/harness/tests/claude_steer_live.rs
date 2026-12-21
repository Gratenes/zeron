#![cfg(unix)]

use std::time::{Duration, Instant};

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{CancellationToken, ClaudeHarness, Harness, RunControls, SteerMessage};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};

#[tokio::test]
#[ignore = "drives the installed Claude Code CLI against a real model"]
async fn real_claude_reads_a_steer_after_the_running_tool_in_the_same_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (steer_tx, steer_rx) = mpsc::channel::<SteerMessage>(8);
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| oneshot::channel().1),
        steering: steer_rx,
        interrupt: CancellationToken::new(),
        turn: Default::default(),
    };
    let request = RunRequest {
        mcp: None,
        prompt: "Run these three shell commands with the Bash tool, one Bash call each, strictly one after another: `sleep 6; echo one`, then `sleep 3; echo two`, then `sleep 3; echo three`. Then reply with one short line saying after which command's output you first saw any new message from me.".into(),
        harness: None,
        model: Some(std::env::var("ZERON_LIVE_CLAUDE_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into())),
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: dir.path().display().to_string(),
        sandbox: SandboxLevel::DangerFullAccess,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    };
    let mut stream = ClaudeHarness::new().run(request, controls).await.expect("run starts");
    let start = Instant::now();
    let mut timeline: Vec<(f64, String)> = Vec::new();
    let mut tool_calls: Vec<String> = Vec::new();
    let mut steered_after_results: Option<usize> = None;
    let mut steered_before_calls: Option<usize> = None;
    let mut results = 0usize;
    let mut text = String::new();
    let mut dones = Vec::new();
    let mut sent = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    loop {
        let event = tokio::time::timeout_at(deadline, stream.next())
            .await
            .expect("run ends in time");
        let Some(event) = event else { break };
        let event = event.expect("event");
        let at = start.elapsed().as_secs_f64();
        match &event {
            AgentEvent::ToolCall { id, .. } => {
                tool_calls.push(id.clone());
                timeline.push((at, format!("tool call {}", tool_calls.len())));
                if !sent {
                    sent = true;
                    steer_tx
                        .send(SteerMessage::text("New message: also include the word PINEAPPLE in your final line."))
                        .await
                        .unwrap();
                    timeline.push((start.elapsed().as_secs_f64(), "steer written".into()));
                }
            }
            AgentEvent::ToolResult { is_error, .. } => {
                results += 1;
                timeline.push((at, format!("tool result {results} (error: {is_error})")));
                assert!(!is_error, "a tool was cut off: {timeline:?}");
            }
            AgentEvent::Steered { .. } => {
                steered_after_results.get_or_insert(results);
                steered_before_calls.get_or_insert(tool_calls.len());
                timeline.push((at, "steered (taken up by the model)".into()));
            }
            AgentEvent::TextDelta { text: t } => text.push_str(t),
            AgentEvent::Done { status, .. } => {
                timeline.push((at, format!("done {status:?}")));
                dones.push(status.clone());
                break;
            }
            _ => {}
        }
    }
    for (at, what) in &timeline {
        eprintln!("{at:7.2}s  {what}");
    }
    eprintln!("final text: {text}");
    assert_eq!(dones, vec![DoneStatus::Completed], "{timeline:?}");
    assert_eq!(steered_after_results, Some(1), "{timeline:?}");
    assert_eq!(steered_before_calls, Some(1), "{timeline:?}");
    assert!(tool_calls.len() >= 2, "{timeline:?}");
    assert!(text.to_uppercase().contains("PINEAPPLE"), "{text}");
}
