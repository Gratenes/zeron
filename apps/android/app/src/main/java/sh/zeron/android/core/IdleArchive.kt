package sh.zeron.android.core

import uniffi.zeron_core.ChatIndicator
import uniffi.zeron_core.SendState
import uniffi.zeron_core.SessionRow

/** The choices for "Archive idle sessions", in days (0: never). Same as the desktop app. */
internal val ARCHIVE_AFTER_DAYS = listOf(0, 1, 3, 7, 14, 30)

internal const val DAY_MS = 86_400_000L

internal fun archiveAfterLabel(days: Int): String = when (days) {
    0 -> "Never"
    1 -> "After 1 day"
    else -> "After $days days"
}

private val BUSY = setOf(ChatIndicator.WORKING, ChatIndicator.WAITING, ChatIndicator.AWAITING_INPUT, ChatIndicator.ERRORED)

/**
 * Sessions nobody has touched for [days]: not pinned, sleeping, running, waiting on you, failed
 * or still sending. A session you brought back from the archive counts as touched then
 * ([cameBack]), so it isn't swept straight back.
 */
internal fun idleSessions(rows: List<SessionRow>, days: Int, nowMs: Long, cameBack: Map<String, Long> = emptyMap()): List<String> {
    if (days <= 0) return emptyList()
    val cutoff = nowMs - days * DAY_MS
    return rows.filter { r ->
        val idleSince = maxOf(r.lastActivityMs, cameBack[r.id] ?: 0L)
        !r.archived && !r.pinned && r.parentChatId == null && r.sleepUntilMs == null && r.wokeAtMs == null &&
            r.indicator !in BUSY &&
            r.sendState != SendState.SENDING && r.sendState != SendState.QUEUED && r.sendState != SendState.FAILED &&
            idleSince in 1 until cutoff
    }.map { it.id }
}

/**
 * Sessions that left the archive since the last look ([wasArchived] then, listed in [live] now)
 * get [nowMs]; ones gone from the workspace are dropped.
 */
internal fun noteCameBack(cameBack: Map<String, Long>, wasArchived: Set<String>?, live: Set<String>, nowMs: Long): Map<String, Long> {
    val next = cameBack.filterKeys { it in live }.toMutableMap()
    if (wasArchived != null) for (id in live) if (id in wasArchived) next[id] = nowMs
    return next
}

internal fun encodeCameBack(m: Map<String, Long>): String = m.entries.joinToString(",") { "${it.key}=${it.value}" }

internal fun decodeCameBack(s: String?): Map<String, Long> =
    s.orEmpty().split(",").mapNotNull { e ->
        val i = e.lastIndexOf('=')
        if (i <= 0) null else e.substring(i + 1).toLongOrNull()?.let { e.substring(0, i) to it }
    }.toMap()
