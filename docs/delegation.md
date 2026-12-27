# Delegating in the background

A chat hands work to child chats, on any provider and any of the person's devices, and ends its turn. Zeron's engine on
the parent's device watches the children, the parent reads **Waiting**, and it is woken once with what settled. Nothing
in it needs a live runtime or a blocking tool call, so it works the same for every harness.

Code: `crates/proto/src/delegation.rs` (types, the wake message), `crates/engine/src/delegation.rs` (store and
supervisor), `crates/engine/src/sessions.rs` (the holdback), `crates/mcp/src/tools/delegation.rs` (tools).

## Who has it

Background delegation is always enabled for Zeron subagents (devices advertise `async-delegation-v1`).
A run is told at launch (`ZERON_ASYNC_DELEGATION`: `parent`, or `child` for a delegated chat).

## Tasks

`create_chat` with a prompt (kind subagent), or `send_message` to a subagent child, registers a `DelegatedTask` on the
parent's engine **before** the message goes out, with the child's row as it stands then as the baseline. Tasks live in
`delegated-tasks.json` in the profile's store and survive restarts. A cohort is what one parent turn started
(`parentTurnId`, that turn's opening message).

A task settles on the first end of the child that moves past its baseline: completed, failed or stopped, or the child
archived or deleted. The child is watched by its synced session row, local or remote alike. A row nobody refreshes says
nothing: a child whose device sleeps is still running (`unreachable` in `task_status`), never failed. A child whose own
turn ended into a wait isn't done. The reply is read from the child's transcript, which may sync after its row (retried
with backoff, two minutes for another device); unread in time, the wake says so and points at `read_chat`.

A later message to the same child supersedes its open task.

A turn cut off by its own engine stopping isn't over: its row's outcome says `resumes`, and the next start picks it up.

With no project, device or folder named, a child works in its parent's folder. The message a parent sends a child tells
it that its final reply goes back by itself; messaging the parent to report is refused unless the child says it must
(`peer: true`).

## Waiting, and the end held back

`Inner::set_status_with_completion` is where every turn's end is published. While the chat has a task whose result it
hasn't been told, an end there keeps its `last_completed_turn` and outcome back, and the row reads `waiting` with the
runtime's own waits and the open tasks together (`WaitingKind::SubagentChat`, with the child, device and harness). A
turn starting drops the held end (it marks its own); nothing left to wait for releases it. So "finished" (the banner,
the chime, a push, `wait_for_turn`) is said once.

A turn whose only open tool calls block on another chat (`wait_for_turn`, or `mode: "wait"`) sets
`Session::blocked_on_wait`: it reads Waiting too, with `status` still `Working`.

## The wake

When the parent has no turn in flight, everything settled within 800 ms of the last goes in one message
(`wake: "all"`: once the whole cohort has). It is marked `Delivered` before it's sent and `Acknowledged` once its turn
starts; a stop between the two finds it missing from the transcript on boot and sends it again. It isn't a queue row, so
a paused queue never holds it. Transcripts show nothing of it: the agent goes on with what came back, as after a native subagent's return
(the working line shows while its turn starts). The children's replies in it are quoted so nothing in them can end
their block or pass for another chat's message.

A result a tool call already returned (`mode: "wait"`, `wait_for_turn`) is acknowledged and not sent again. A blocking
call that times out goes on in the background.

## In the transcript

The call that hands work over is a line on the transcript's activity tree and a row a chat (`ds/delegation`): how each
stands now (it follows the chat), its title, agent and device; a click opens it. Which chat each request became is said by Zeron's MCP server as the call goes
(`NoteHanded` → `AgentEvent::Handed`), since harnesses drop MCP results before the engine sees them. The transcript keeps
titles, agents, recipients and chat ids of these calls, never the prompt or message (`delegation::badge`).

A parent waiting is under way: it stays on the sidebar's Working shelf, its row as it was, with Waiting's glyph. What it
waits on, and for how long, is on its hover card.

## Questions and approvals

A child's question wakes a waiting parent after 5 s, with its request id for `respond_to_input`; answered or dismissed
first, the wake is dropped. An approval is never an agent's to give here. Both show on the child's row in the
parent's Subagents tray (an approval with Allow once and Deny, a short question with its options to press), whose rows come first and whose tab and pill wear the ask, and on the parent's own
row in the sidebar. Nothing opens itself.

## Stop

**Stop this chat** (a plain `interrupt`) ends this chat's own turn and nothing else. Its children keep running and their
results still wake it. A chat that only waits has no turn to end, so it goes on waiting. A turn that was stopped starts no
more children.

A message sent just before the Stop that the agent hadn't started runs next, in a fresh turn, and messages queued for
later follow it in their order. With none, the queued messages wait until one is sent or released by hand. A message
that itself started the turn is what the Stop stops. Two presses in a row are one Stop, and a Stop only ever ends the
turn that ran when it was pressed: if that one ended meanwhile, on its own or because a message took its place, the turn
after it goes on.

**Stop everything** (`interrupt` with `everything: <stop id>`, RPC `StopEverything`) also stops every chat below this one
that is running, on any device, delegated or not, and disposes the results it was waiting for. Nothing starts again by
itself, also after a restart of the engine. Every message in the queues of the chats it stopped is held, what was sent
and never run first (`held` on the queue's row). Archiving the chat, cancelling a delegated task and quitting the app
stop the same way.

**Resume everything** (`resumeStopped`, RPC `ResumeEverything`) continues the chats that stop ended, each where it left
off, and waits for their results again. A chat that had finished, was stopped on its own, or has been sent a message
since is left as it is.

A held message stays in its queue until the person sends it (`SendQueuedMessageNow`, `SteerQueuedMessageNow`, or an edit
finished with `releaseUnchanged`), before a Resume or after one. One whose images are still on their way goes once they
land. It holds nothing else up: a message queued after the stop goes past it as the queue's own rules say, and sending
one lets no other go. Only a message from another chat's agent goes on with a Resume, since that agent may be waiting
for what comes of it.

| RPC | Params | Reply |
| --- | --- | --- |
| `StopEverything` | `{ chatId }` | `{ commandId, stopId, resumable }` |
| `ResumeEverything` | `{ chatId }` | `{ commandId }` |

`Session.stopped` (`{ since, stopIds, ownTurn, chats }`) is there while there is something to resume; a stop that only
held the person's messages has nothing. The phone's core has it on its session rows. The chat's device
says it can with the `stop-everything-v1` capability; one without it treats both stops as its old Stop, which stops the
delegated children too, and can't resume.

## Reaching other chats

With it on, an agent acts on its own children. `send_message`, `interrupt_chat`,
`respond_to_input` and `archive_chat` on any other chat need `peer: true`, for when the person asked, it's answering a
message that chat sent, or there is no other way. Standalone chats (`kind: "chat"`, on any device) are still there for
the same cases. Reading chats is open.

## Access

A child asked for no access mode gets the broadest of its harness's modes no wider than its parent's. A mode asked for
and not supported is refused.
