package sh.zeron.android.ui

import uniffi.zeron_core.ChatIndicator
import uniffi.zeron_core.FrontPage
import uniffi.zeron_core.PullRequestGroups
import uniffi.zeron_core.SectionView
import uniffi.zeron_core.SessionRow
import uniffi.zeron_core.WorkspaceSnapshot

/** A session row for tests; name the fields a test cares about. */
fun testRow(
    id: String,
    indicator: ChatIndicator = ChatIndicator.IDLE,
    unseen: Boolean = false,
    archived: Boolean = false,
    pinned: Boolean = false,
    isCloud: Boolean = false,
    parentChatId: String? = null,
    delegated: Boolean = false,
    sleepUntilMs: Long? = null,
    deviceId: String = "mac",
    deviceName: String? = null,
    lastActivityMs: Long = 0,
) = SessionRow(
    id = id, revision = 0u, title = id, hasTitle = true, preview = null, project = null,
    deviceId = deviceId, deviceName = deviceName, deviceOnline = true, isCloud = isCloud,
    harness = null, harnessLabel = null, model = null, modelLabel = null, reasoning = null,
    branch = null, cwd = null, indicator = indicator, hostIndicator = indicator,
    workingSinceMs = null, lastActivityMs = lastActivityMs, timeLabel = "", createdAtMs = 0,
    unseen = unseen, archived = archived, pinned = pinned, sectionId = null, pullRequest = null,
    sendState = null, parentChatId = parentChatId, delegated = delegated, waitingOn = emptyList(),
    waitingSinceMs = null, childAsks = false, roomGen = 2u, sleepUntilMs = sleepUntilMs, wokeAtMs = null, waitsOnProcess = false,
)

fun testWorkspace(
    pinned: List<SessionRow> = emptyList(),
    sections: List<SectionView> = emptyList(),
    recent: List<SessionRow> = emptyList(),
    archived: List<SessionRow> = emptyList(),
) = WorkspaceSnapshot(
    revision = 1u, computedAtMs = 0, pinsReady = true, synced = true,
    front = FrontPage(pinned = pinned, sections = sections, recent = recent),
    projects = emptyList(), projectless = emptyList(),
    pullRequests = PullRequestGroups(open = emptyList(), merged = emptyList(), closed = emptyList()),
    archived = archived, devices = emptyList(),
)
