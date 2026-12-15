package sh.zeron.android.core

import org.junit.Assert.assertEquals
import org.junit.Test
import sh.zeron.android.ui.testRow
import uniffi.zeron_core.ChatIndicator

class IdleArchiveTest {
    private val now = 100 * DAY_MS

    @Test fun neverArchivesWhenOff() {
        assertEquals(emptyList<String>(), idleSessions(listOf(testRow("a", lastActivityMs = 1)), 0, now))
    }

    @Test fun archivesOnlyPastTheCutoff() {
        val rows = listOf(
            testRow("old", lastActivityMs = now - 8 * DAY_MS),
            testRow("recent", lastActivityMs = now - 2 * DAY_MS),
        )
        assertEquals(listOf("old"), idleSessions(rows, 7, now))
    }

    @Test fun keepsPinnedBusyAndSleeping() {
        val old = now - 30 * DAY_MS
        val rows = listOf(
            testRow("pinned", lastActivityMs = old, pinned = true),
            testRow("working", lastActivityMs = old, indicator = ChatIndicator.WORKING),
            testRow("asks", lastActivityMs = old, indicator = ChatIndicator.AWAITING_INPUT),
            testRow("failed", lastActivityMs = old, indicator = ChatIndicator.ERRORED),
            testRow("asleep", lastActivityMs = old, sleepUntilMs = now + DAY_MS),
            testRow("done", lastActivityMs = old, indicator = ChatIndicator.COMPLETED),
        )
        assertEquals(listOf("done"), idleSessions(rows, 7, now))
    }

    @Test fun broughtBackCountsAsTouched() {
        val rows = listOf(testRow("back", lastActivityMs = now - 30 * DAY_MS))
        assertEquals(emptyList<String>(), idleSessions(rows, 7, now, mapOf("back" to now - DAY_MS)))
    }

    @Test fun notesSessionsLeavingTheArchive() {
        val m = noteCameBack(mapOf("gone" to 5L), wasArchived = setOf("a"), live = setOf("a", "b"), nowMs = 9L)
        assertEquals(mapOf("a" to 9L), m)
        assertEquals(m, decodeCameBack(encodeCameBack(m)))
    }
}
