use super::*;
use crate::delegation::{self, Delegations, StopRecord, StoppedChat, Stopping};
use crate::sessions::TurnMark;
use zeron_proto::DoneStatus;

const SAME_PRESS_MS: i64 = 700;
const RESTART_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
const HELD: &str = "cancelled by the Stop sent after it";
const TURN_OVER: &str = "that turn had already ended";
const CARRY_ON: &str = "Continue where you left off.";

type Outcome = (SessionCommandStatus, Option<String>);

#[derive(Debug, Clone)]
pub(super) struct StopMark {
    command_id: String,
    issued_by: String,
    issued_at: i64,
    everything: bool,
    restarts: bool,
    acted: bool,
    same_press: Vec<String>,
}

impl StopMark {
    fn new(entry: &SessionCommandEntry, restarts: bool) -> Self {
        Self {
            command_id: entry.id.clone(),
            issued_by: entry.issued_by.clone(),
            issued_at: entry.issued_at,
            everything: matches!(entry.payload, SessionCommandPayload::Interrupt { everything: Some(_), .. }),
            restarts,
            acted: false,
            same_press: Vec::new(),
        }
    }
}

fn from_an_agent(row: &QueuedMessage) -> bool {
    zeron_proto::agent_messages::agent_message_sender(&row.text).is_some()
}

fn restart_with(stop: &SessionCommandEntry) -> &[String] {
    match &stop.payload {
        SessionCommandPayload::Interrupt { everything: None, restart_with } => restart_with,
        _ => &[],
    }
}

fn is_prompt(command: &SessionCommandEntry) -> bool {
    matches!(
        command.payload,
        SessionCommandPayload::Run { .. } | SessionCommandPayload::Steer { .. }
    )
}

fn prompt_id(command: &SessionCommandEntry) -> Option<&str> {
    match &command.payload {
        SessionCommandPayload::Run { message_id, .. } => Some(message_id),
        SessionCommandPayload::Steer { message_id, .. } => {
            Some(message_id.as_deref().unwrap_or(&command.id))
        }
        _ => None,
    }
}

fn prompts_before<'a>(
    commands: &'a [SessionCommandEntry],
    stop: &'a SessionCommandEntry,
) -> impl Iterator<Item = &'a SessionCommandEntry> {
    let at = commands.iter().position(|c| c.id == stop.id);
    commands
        .iter()
        .enumerate()
        .filter(move |(i, c)| match at {
            Some(at) => *i < at,
            None => c.issued_at <= stop.issued_at,
        })
        .map(|(_, c)| c)
        .filter(|c| is_prompt(c))
}

fn pending_before(commands: &[SessionCommandEntry], stop: &SessionCommandEntry) -> Vec<String> {
    prompts_before(commands, stop)
        .filter(|c| c.status == SessionCommandStatus::Pending)
        .filter_map(prompt_id)
        .map(str::to_owned)
        .collect()
}

fn prompt_between(commands: &[SessionCommandEntry], one: &str, other: &str) -> bool {
    let at = |id: &str| commands.iter().position(|c| c.id == id);
    match (at(one), at(other)) {
        (Some(a), Some(b)) => commands[a.min(b)..a.max(b)].iter().any(is_prompt),
        _ => false,
    }
}

pub(super) fn asked_turn_is_over(
    sessions: &SessionsEngine,
    chat_id: &str,
    stop: &SessionCommandEntry,
    messages: &[Arc<SessionMessageEntry>],
    commands: &[SessionCommandEntry],
) -> bool {
    let Some(asked) = stop.based_on.as_ref().and_then(|b| b.turn_id.as_deref()) else {
        return false;
    };
    let Some(at) = messages.iter().position(|m| m.id == asked) else {
        return false;
    };
    let asked = &messages[at];
    let newer: Vec<&str> = messages[at + 1..]
        .iter()
        .filter(|m| m.role == MessageRole::User)
        .map(|m| m.id.as_str())
        .collect();
    let sent = |same_device: bool| -> HashSet<&str> {
        prompts_before(commands, stop)
            .filter(|c| !same_device || c.issued_by == stop.issued_by)
            .filter_map(prompt_id)
            .collect()
    };
    let earlier = sent(false);
    if newer.iter().any(|id| !earlier.contains(id)) {
        return true;
    }
    if asked.role != MessageRole::Assistant || asked.status == Some(MessageStatus::Streaming) {
        return false;
    }
    let turn = sessions.turn_mark(chat_id);
    if turn.as_ref().is_some_and(|turn| asked.created_at >= turn.began_ms) {
        return false;
    }
    if newer.is_empty() && (turn.is_some() || pending_before(commands, stop).is_empty()) {
        return false;
    }
    let own = sent(true);
    let ended_after = asked
        .duration_ms
        .is_some_and(|ran| asked.created_at + ran > stop.issued_at);
    ended_after || newer.iter().any(|id| !own.contains(id))
}

fn pressed_at_reply(
    messages: &[Arc<SessionMessageEntry>],
    stop: &SessionCommandEntry,
    turn: &TurnMark,
) -> bool {
    let shown = stop.based_on.as_ref().and_then(|b| b.turn_id.as_deref());
    messages.iter().any(|m| {
        Some(m.id.as_str()) == shown
            && m.role == MessageRole::Assistant
            && m.created_at >= turn.began_ms
    })
}

impl DocHost {
    pub(super) async fn execute(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
    ) -> Result<Outcome, EngineError> {
        let Some(message_id) = prompt_id(entry).map(str::to_owned) else {
            return self.execute_command(sessions, handle, entry).await;
        };
        if self.sent_before_a_stop(sessions, handle, entry) {
            let _drain = handle.drain_lock.lock().await;
            if self.held_back_by_stop(sessions, handle, entry) {
                self.hold_prompt(sessions, handle, entry, &message_id);
                return Ok((SessionCommandStatus::Applied, Some(HELD.into())));
            }
        }
        let outcome = self.execute_command(sessions, handle, entry).await;
        if sessions.take_dropped(&handle.chat_id, &message_id) {
            let drain = handle.drain_lock.lock().await;
            self.hold_prompt(sessions, handle, entry, &message_id);
            drop(drain);
            self.drain_queue(handle).await;
            return Ok((SessionCommandStatus::Applied, Some(HELD.into())));
        }
        if !sessions.turn_live(&handle.chat_id) && self.is_queued(handle, &message_id) {
            let drain = handle.drain_lock.lock().await;
            if self.held_back_by_stop(sessions, handle, entry) {
                sessions.forget_cancelled(&handle.chat_id, &message_id);
                handle.queue_paused.store(true, Ordering::Release);
                if self.everything_stopped(sessions, handle) {
                    self.keep_held(sessions, handle, |row| row.id == message_id);
                }
            }
            drop(drain);
            self.drain_queue(handle).await;
        }
        outcome
    }

    fn is_queued(&self, handle: &ChatDocHandle, message_id: &str) -> bool {
        handle
            .doc
            .read_queue()
            .is_ok_and(|queue| queue.iter().any(|row| row.id == message_id))
    }

    fn stops_after(&self, handle: &ChatDocHandle, entry: &SessionCommandEntry, stop_id: &str) -> bool {
        let Ok(commands) = handle.doc.read_commands() else {
            return false;
        };
        let at = |id: &str| commands.iter().position(|c| c.id == id);
        matches!((at(&entry.id), at(stop_id)), (Some(prompt), Some(stop)) if prompt < stop)
    }

    fn sent_before_a_stop(
        &self,
        sessions: &SessionsEngine,
        handle: &ChatDocHandle,
        entry: &SessionCommandEntry,
    ) -> bool {
        let mark = lock(&handle.stopped_by).clone();
        match mark {
            Some(mark) => self.stops_after(handle, entry, &mark.command_id),
            None => sessions
                .stop_store()
                .is_some_and(|store| store.held_by_stop(&handle.chat_id)),
        }
    }

    fn held_back_by_stop(
        &self,
        sessions: &SessionsEngine,
        handle: &ChatDocHandle,
        entry: &SessionCommandEntry,
    ) -> bool {
        if let Some(mark) = lock(&handle.stopped_by).clone() {
            return !mark.restarts && self.stops_after(handle, entry, &mark.command_id);
        }
        sessions.stop_store().is_some_and(|store| {
            store
                .stops(&handle.chat_id, None)
                .iter()
                .any(|stop| !stop.moved_on && self.stops_after(handle, entry, &stop.command_id))
        })
    }

    fn everything_stopped(&self, sessions: &SessionsEngine, handle: &ChatDocHandle) -> bool {
        lock(&handle.stopped_by).as_ref().is_some_and(|mark| mark.everything)
            || sessions
                .stop_store()
                .is_some_and(|store| store.held_by_stop(&handle.chat_id))
    }

    fn keep_held(
        &self,
        sessions: &SessionsEngine,
        handle: &ChatDocHandle,
        which: impl Fn(&QueuedMessage) -> bool,
    ) {
        if let Err(err) = handle.doc.set_queued_held(true, which) {
            tracing::warn!(chat = %handle.chat_id, error = %err, "queued messages not held after a Stop");
        }
        handle.publish_queue();
        let queue = handle.doc.read_queue().unwrap_or_default();
        for row in queue.iter().filter(|row| row.held) {
            sessions.forget_cancelled(&handle.chat_id, &row.id);
        }
        if queue.iter().any(|row| row.held && from_an_agent(row))
            && let Some(store) = sessions.stop_store()
        {
            store.note_messages(&handle.chat_id);
            sessions.refresh_stopped(&handle.chat_id);
        }
    }

    fn let_go_of_agent_messages(&self, handle: &ChatDocHandle) {
        match handle.doc.set_queued_held(false, from_an_agent) {
            Ok(true) => handle.publish_queue(),
            Ok(false) => {}
            Err(err) => {
                tracing::warn!(chat = %handle.chat_id, error = %err, "an agent's held messages stay held");
            }
        }
    }

    fn hold_prompt(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
        message_id: &str,
    ) {
        let (prompt, attachments) = match &entry.payload {
            SessionCommandPayload::Run { request, .. } => {
                (request.prompt.clone(), request.attachments.clone())
            }
            SessionCommandPayload::Steer { prompt, .. } => (prompt.clone(), Vec::new()),
            _ => return,
        };
        self.hold_unrun(sessions, handle, QueuedMessage {
            id: message_id.to_owned(),
            text: queued_row_text(&prompt, !attachments.is_empty()).to_owned(),
            attachments,
            hold_for_turn_end: false,
            issued_by: entry.issued_by.clone(),
            issued_at: entry.issued_at.min(now_ms()),
            edited_at: None,
            delivery_gate: None,
            config: None,
            held: false,
        });
        if self.everything_stopped(sessions, handle) {
            let resumed = lock(&handle.stopped_by).as_ref().is_some_and(|mark| mark.restarts);
            self.keep_held(sessions, handle, |row| {
                row.id == message_id && !(resumed && from_an_agent(row))
            });
        } else {
            handle.queue_paused.store(true, Ordering::Release);
        }
        handle.publish_queue();
        tracing::info!(chat = %handle.chat_id, "prompt sent before a Stop that has acted: held in the queue");
    }

    fn hold_unrun(&self, sessions: &SessionsEngine, handle: &Arc<ChatDocHandle>, row: QueuedMessage) {
        let chat_id = &handle.chat_id;
        sessions.forget_cancelled(chat_id, &row.id);
        let queue = handle.doc.read_queue().unwrap_or_default();
        if !queue.iter().any(|r| r.id == row.id) {
            let slot = {
                let mut held = lock(&handle.stop_held);
                held.retain(|id| queue.iter().any(|r| r.id == *id));
                let slot = queue.iter().take_while(|r| held.contains(&r.id)).count();
                held.push(row.id.clone());
                slot
            };
            if let Err(err) = handle.doc.insert_queued(slot, &row) {
                tracing::warn!(chat = %chat_id, error = %err, "message cancelled by a Stop not kept in the queue");
                return;
            }
        }
        let last = handle
            .doc
            .read_entries_shared()
            .ok()
            .and_then(|entries| entries.last().map(|e| e.id == row.id))
            .unwrap_or(false);
        if !sessions.has_run(chat_id) || (last && !sessions.turn_live(chat_id)) {
            if let Err(err) = handle.doc.remove_message(&row.id) {
                tracing::warn!(chat = %chat_id, error = %err, "a held message stays in the transcript");
            }
        }
    }

    fn just_sent_rows(&self, handle: &ChatDocHandle, stop: &SessionCommandEntry) -> Vec<String> {
        let queue = handle.doc.read_queue().unwrap_or_default();
        let sent = lock(&handle.held_sends);
        let steered = lock(&handle.steered_rows);
        let named = restart_with(stop);
        queue
            .into_iter()
            .filter(|row| row.delivery_gate.is_none() && !row.held)
            .filter(|row| {
                sent.contains_key(&row.id) || steered.contains(&row.id) || named.contains(&row.id)
            })
            .map(|row| row.id)
            .collect()
    }

    fn move_rows(&self, handle: &ChatDocHandle, rows: &[String], to: usize) {
        let queue = handle.doc.read_queue().unwrap_or_default();
        let there = queue.iter().skip(to).map(|row| &row.id).take(rows.len()).eq(rows);
        if there {
            return;
        }
        for (i, id) in rows.iter().enumerate() {
            match handle.doc.take_queued(id) {
                Ok(Some(row)) => {
                    if let Err(err) = handle.doc.insert_queued(to + i, &row) {
                        tracing::error!(chat = %handle.chat_id, error = %err, "a queued message was not moved");
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(chat = %handle.chat_id, error = %err, "a queued message was not moved");
                }
            }
        }
    }

    pub(super) async fn stop_this_chat(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
    ) -> Result<Outcome, EngineError> {
        let chat_id = &handle.chat_id;
        let pressed_in = sessions.turn_mark(chat_id);
        let asked = delegation::current_turn(self, chat_id);
        if pressed_in.is_none() {
            self.await_earlier_prompts(sessions, handle, &entry.id).await;
        }
        let drain = handle.drain_lock.lock().await;
        let commands = handle.doc.read_commands()?;
        if self.is_same_press(handle, entry, &commands) {
            return Ok((
                SessionCommandStatus::Superseded,
                Some("the same press as the Stop before it".into()),
            ));
        }
        let turn = sessions.turn_mark(chat_id);
        let current = delegation::current_turn(self, chat_id);
        let newer = turn.as_ref().is_some_and(|turn| {
            !pressed_at_reply(&handle.doc.read_entries_shared().unwrap_or_default(), entry, turn)
                && (sessions.began_since(chat_id, turn, entry.issued_at)
                    || (pressed_in.as_ref().is_some_and(|pressed| pressed != turn) && current != asked))
        });
        if newer {
            return Ok((SessionCommandStatus::Superseded, Some(TURN_OVER.into())));
        }
        let live = turn.is_some() || sessions.turn_live(chat_id);
        let restarts = live || pressed_in.is_some();
        let pending = pending_before(&commands, entry);
        *lock(&handle.stopped_by) = Some(StopMark::new(entry, restarts));
        if !restarts {
            sessions.cancel_sent_messages(chat_id, pending.clone());
        }
        if !live && !sessions.holds_background_work(chat_id) {
            return Ok((SessionCommandStatus::Applied, Some("nothing was running here".into())));
        }
        handle.queue_frozen_by_recovery.store(false, Ordering::Release);
        handle.queue_paused.store(true, Ordering::Release);
        if live && let Some(store) = sessions.stop_store() {
            store.cut_turn(chat_id, &current);
        }
        let rows = self.just_sent_rows(handle, entry);
        let restarting =
            restarts && (!pending.is_empty() || !rows.is_empty() || sessions.has_unrun_steers(chat_id));
        if restarting {
            sessions.expect_restart(chat_id);
        }
        let mut stopped = match sessions.stop_run(chat_id, turn.as_ref()).await {
            Ok(stopped) => stopped,
            Err(err) => {
                handle.queue_paused.store(false, Ordering::Release);
                sessions.forgo_restart(chat_id);
                return Err(err);
            }
        };
        if stopped.overtaken {
            handle.queue_paused.store(false, Ordering::Release);
            sessions.restarted(chat_id);
            if let Some(store) = sessions.stop_store() {
                store.reopen_turn(chat_id, &delegation::current_turn(self, chat_id));
            }
            self.note_same_presses(handle, entry);
            drop(drain);
            self.drain_queue(handle).await;
            return Ok((SessionCommandStatus::Superseded, Some(TURN_OVER.into())));
        }
        let rows = self.just_sent_rows(handle, entry);
        if !stopped.ran {
            handle.queue_paused.store(false, Ordering::Release);
        }
        if self.dispatch_guard().is_none() {
            for steer in stopped.take_sent_before() {
                self.hold_steer(sessions, handle, steer);
            }
        }
        if restarts && !rows.is_empty() {
            self.move_rows(handle, &rows, 0);
        }
        if restarts && (stopped.has_unrun() || !rows.is_empty()) {
            handle.queue_paused.store(false, Ordering::Release);
        }
        handle.publish_queue();
        sessions.run_again(chat_id, stopped).await;
        if restarting {
            self.watch_restart(sessions, handle, entry);
        }
        self.note_same_presses(handle, entry);
        drop(drain);
        self.drain_queue(handle).await;
        Ok((SessionCommandStatus::Applied, None))
    }

    fn is_same_press(
        &self,
        handle: &ChatDocHandle,
        entry: &SessionCommandEntry,
        commands: &[SessionCommandEntry],
    ) -> bool {
        let Some(mark) = lock(&handle.stopped_by).clone() else {
            return false;
        };
        mark.same_press.contains(&entry.id)
            || (mark.acted
                && mark.issued_by == entry.issued_by
                && (entry.issued_at - mark.issued_at).abs() < SAME_PRESS_MS
                && !prompt_between(commands, &mark.command_id, &entry.id))
    }

    fn note_same_presses(&self, handle: &ChatDocHandle, entry: &SessionCommandEntry) {
        let commands = handle.doc.read_commands().unwrap_or_default();
        let Some(at) = commands.iter().position(|c| c.id == entry.id) else {
            return;
        };
        let again = commands[at + 1..]
            .iter()
            .take_while(|c| !is_prompt(c))
            .filter(|c| matches!(c.payload, SessionCommandPayload::Interrupt { everything: None, .. }))
            .map(|c| c.id.clone())
            .collect();
        if let Some(mark) = lock(&handle.stopped_by).as_mut() {
            mark.acted = true;
            mark.same_press = again;
        }
    }

    fn watch_restart(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
    ) {
        let (host, sessions, entry) = (self.clone(), sessions.clone(), entry.clone());
        let weak = Arc::downgrade(handle);
        let chat_id = handle.chat_id.clone();
        self.spawn_worker(async move {
            let deadline = tokio::time::Instant::now() + RESTART_WAIT;
            while tokio::time::Instant::now() < deadline {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                if !sessions.restart_expected(&chat_id) {
                    return;
                }
                let Some(handle) = weak.upgrade() else { break };
                let _drain = handle.drain_lock.lock().await;
                let commands = handle.doc.read_commands().unwrap_or_default();
                let waiting = !pending_before(&commands, &entry).is_empty()
                    || (!handle.queue_paused.load(Ordering::Acquire)
                        && !host.just_sent_rows(&handle, &entry).is_empty());
                if !waiting && !sessions.turn_live(&chat_id) {
                    break;
                }
            }
            sessions.forgo_restart(&chat_id);
        });
    }

    fn hold_steer(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        steer: crate::sessions::UnrunSteer,
    ) {
        let attachments = steer
            .request
            .as_ref()
            .map(|request| request.attachments.clone())
            .unwrap_or_default();
        let row = QueuedMessage {
            id: steer.message_id.clone(),
            text: queued_row_text(&steer.prompt, !attachments.is_empty()).to_owned(),
            attachments,
            hold_for_turn_end: false,
            issued_by: self.inner.config.device_id.clone(),
            issued_at: now_ms(),
            edited_at: None,
            delivery_gate: None,
            config: None,
            held: false,
        };
        self.hold_unrun(sessions, handle, row);
        if let Some(request) = steer.request {
            lock(&handle.held_sends).insert(steer.message_id, request);
        }
    }

    fn stop_side_chats(
        &self,
        sessions: &SessionsEngine,
        store: &Delegations,
        chat_id: &str,
        stop_id: &str,
        command_id: &str,
        turn: Option<String>,
    ) {
        let children = || -> Vec<StoppedChat> {
            store
                .stops(chat_id, Some(stop_id))
                .into_iter()
                .flat_map(|stop| stop.chats)
                .collect()
        };
        let known: HashSet<String> = children().into_iter().map(|child| child.chat_id).collect();
        let (running, ended) = self
            .workspace()
            .and_then(|ws| {
                let rows = ws.merged_sessions(&sessions.watch_sessions());
                let running = delegation::running_below(chat_id, &ws.read_chats().ok()?, &rows);
                Some((running, store.ended_children(chat_id, &rows)))
            })
            .unwrap_or_default();
        store.stop_everything(chat_id, stop_id, command_id, Stopping {
            turn,
            chats: running,
            ended,
            ..Stopping::default()
        });
        for child in children() {
            if !known.contains(&child.chat_id) {
                delegation::interrupt_for(self, &child.chat_id, stop_id);
            }
        }
    }

    pub(super) async fn stop_everything_here(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
        stop_id: &str,
    ) -> Result<Outcome, EngineError> {
        let chat_id = &handle.chat_id;
        let Some(store) = sessions.stop_store() else {
            return self.stop_this_chat(sessions, handle, entry).await;
        };
        if store.was_resumed(chat_id, stop_id) {
            return Ok((
                SessionCommandStatus::Superseded,
                Some("resumed before it got here".into()),
            ));
        }
        let turn = || {
            sessions
                .turn_live(chat_id)
                .then(|| delegation::current_turn(self, chat_id))
        };
        let waited = store.waiting_on(chat_id).is_some();
        sessions.drop_held_end(chat_id);
        self.stop_side_chats(sessions, &store, chat_id, stop_id, &entry.id, turn());
        let _drain = handle.drain_lock.lock().await;
        sessions.forgo_restart(chat_id);
        let pending = pending_before(&handle.doc.read_commands()?, entry);
        *lock(&handle.stopped_by) = Some(StopMark::new(entry, false));
        sessions.cancel_sent_messages(chat_id, pending.clone());
        let live = sessions.turn_live(chat_id);
        let background = sessions.holds_background_work(chat_id);
        let from_agents = handle.doc.read_queue()?.iter().any(from_an_agent);
        let holds = !pending.is_empty()
            || !self.just_sent_rows(handle, entry).is_empty()
            || from_agents
            || sessions.has_unrun_steers(chat_id);
        store.stop_everything(chat_id, stop_id, &entry.id, Stopping {
            turn: turn(),
            own_turn: live || sessions.awaits_background(chat_id),
            holds,
            ..Stopping::default()
        });
        let recorded = |store: &Delegations| {
            store.stops(chat_id, Some(stop_id)).into_iter().any(|stop| {
                stop.own_turn || !stop.chats.is_empty() || !stop.tasks.is_empty()
            })
        };
        if recorded(&store) || holds || background {
            handle.queue_frozen_by_recovery.store(false, Ordering::Release);
            handle.queue_paused.store(true, Ordering::Release);
        }
        if waited {
            sessions.release_waits(chat_id);
        }
        if live || background {
            let mut stopped = sessions.stop_run(chat_id, None).await?;
            for steer in stopped.take_sent_before() {
                self.hold_steer(sessions, handle, steer);
            }
            sessions.run_again(chat_id, stopped).await;
        }
        let mut rows = self.just_sent_rows(handle, entry);
        for id in &rows {
            sessions.forget_cancelled(chat_id, id);
        }
        let holds = holds || !rows.is_empty();
        let ahead = {
            let mut held = lock(&handle.stop_held);
            let queue = handle.doc.read_queue().unwrap_or_default();
            let ahead = queue.iter().take_while(|row| held.contains(&row.id)).count();
            rows.retain(|id| !queue[..ahead].iter().any(|row| row.id == *id));
            held.extend(rows.iter().cloned());
            ahead
        };
        self.move_rows(handle, &rows, ahead);
        if recorded(&store) || holds || background {
            handle.queue_paused.store(true, Ordering::Release);
        }
        self.stop_side_chats(sessions, &store, chat_id, stop_id, &entry.id, None);
        self.keep_held(sessions, handle, |_| true);
        if !holds && !recorded(&store) {
            store.drop_stops(chat_id, &[stop_id.to_owned()]);
        }
        sessions.refresh_stopped(chat_id);
        Ok((SessionCommandStatus::Applied, None))
    }

    pub(super) async fn resume_everything_here(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
        stop_id: Option<&str>,
    ) -> Result<Outcome, EngineError> {
        let chat_id = &handle.chat_id;
        self.await_earlier_controls(handle, &entry.id).await;
        let Some(store) = sessions.stop_store() else {
            return Ok((SessionCommandStatus::Rejected, Some("nothing to resume".into())));
        };
        let Some(_dispatch) = self.dispatch_guard() else {
            return Ok((SessionCommandStatus::Rejected, Some("the engine is stopping".into())));
        };
        let drain = handle.drain_lock.lock().await;
        let stops = store.stops(chat_id, stop_id);
        if let Some(id) = stop_id {
            store.note_resumed(chat_id, id);
        }
        if stops.is_empty() {
            if !store.held_by_stop(chat_id) {
                self.let_go_of_agent_messages(handle);
                drop(drain);
                self.drain_queue(handle).await;
            }
            return Ok((SessionCommandStatus::Applied, Some("nothing to resume".into())));
        }
        let ids: Vec<String> = stops.iter().map(|stop| stop.stop_id.clone()).collect();
        for id in &ids {
            store.note_resumed(chat_id, id);
        }
        self.restore_tasks(sessions, handle, &store, &stops);
        for stop in &stops {
            for child in &stop.chats {
                self.resume_side_chat(sessions, child, &stop.stop_id);
            }
        }
        let held = stops.iter().any(|stop| !stop.moved_on);
        let own_turn = stops.iter().any(|stop| stop.own_turn && !stop.moved_on);
        if let Some(mark) = lock(&handle.stopped_by).as_mut()
            && stops.iter().any(|stop| stop.command_id == mark.command_id)
        {
            mark.restarts = true;
        }
        if own_turn
            && !sessions.turn_live(chat_id)
            && let Err(err) = sessions.continue_stopped_turn(chat_id).await
        {
            tracing::warn!(chat = %chat_id, error = %err, "a stopped turn wasn't resumed");
        }
        if held {
            handle.queue_frozen_by_recovery.store(false, Ordering::Release);
            handle.queue_paused.store(false, Ordering::Release);
        }
        store.drop_stops(chat_id, &ids);
        sessions.refresh_delegated(chat_id);
        sessions.refresh_stopped(chat_id);
        let released = held || !store.held_by_stop(chat_id);
        if released {
            self.let_go_of_agent_messages(handle);
        }
        drop(drain);
        if released {
            self.drain_queue(handle).await;
        }
        Ok((SessionCommandStatus::Applied, None))
    }

    fn restore_tasks(
        &self,
        sessions: &SessionsEngine,
        handle: &ChatDocHandle,
        store: &Delegations,
        stops: &[StopRecord],
    ) {
        for task in stops.iter().flat_map(|stop| &stop.tasks) {
            if task.target_device_id == self.inner.config.device_id {
                sessions.show_row(&task.child_chat_id);
            }
        }
        let entries = handle.doc.read_entries_shared().unwrap_or_default();
        let rows = self
            .workspace()
            .map(|ws| ws.merged_sessions(&sessions.watch_sessions()))
            .unwrap_or_default();
        store.restore(
            stops,
            |message| entries.iter().any(|e| e.id == message),
            |task| {
                if self.resumes_stops(&task.target_device_id) {
                    return None;
                }
                rows.iter()
                    .find(|row| row.chat_id == task.child_chat_id && row.device_id == task.target_device_id)
                    .and_then(|row| row.last_turn_outcome)
                    .filter(|outcome| outcome.status == DoneStatus::Interrupted)
                    .map(|outcome| outcome.finished_at)
            },
        );
    }

    pub(crate) fn resumes_stops(&self, device_id: &str) -> bool {
        device_id == self.inner.config.device_id
            || self.workspace().is_some_and(|ws| {
                ws.read_devices().is_ok_and(|devices| {
                    devices.iter().any(|d| {
                        d.id == device_id
                            && d.supports(zeron_proto::capabilities::STOP_EVERYTHING_V1)
                    })
                })
            })
    }

    fn resume_side_chat(&self, sessions: &SessionsEngine, child: &StoppedChat, stop_id: &str) {
        let Some(ws) = self.workspace() else {
            return;
        };
        let Some(chat) = ws.chat(&child.chat_id).ok().flatten().filter(|chat| !chat.archived) else {
            return;
        };
        let payload = if self.resumes_stops(&chat.device_id) {
            SessionCommandPayload::ResumeStopped {
                stop_id: Some(stop_id.to_owned()),
            }
        } else {
            let stopped = ws
                .merged_sessions(&sessions.watch_sessions())
                .iter()
                .any(|row| {
                    row.chat_id == chat.id
                        && row.device_id == chat.device_id
                        && row.status == zeron_proto::SessionStatus::Idle
                        && row
                            .last_turn_outcome
                            .is_some_and(|outcome| outcome.status == DoneStatus::Interrupted)
                });
            if !stopped {
                return;
            }
            SessionCommandPayload::Steer {
                prompt: CARRY_ON.to_owned(),
                message_id: Some(new_id()),
            }
        };
        if let Err(err) = self.queue_command(&chat.id, payload) {
            tracing::warn!(chat = %chat.id, error = %err, "a stopped side chat couldn't be resumed");
        }
    }
}
