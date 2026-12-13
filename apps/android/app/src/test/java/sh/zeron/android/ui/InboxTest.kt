package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.zeron_core.ChatIndicator
import java.time.ZoneId
import java.time.ZonedDateTime

class InboxTest {
    private val rows = listOf(
        testRow("ask", ChatIndicator.AWAITING_INPUT),
        testRow("broke", ChatIndicator.ERRORED),
        testRow("done", ChatIndicator.COMPLETED, unseen = true),
        testRow("read", ChatIndicator.COMPLETED, unseen = false),
        testRow("busy", ChatIndicator.WORKING),
        testRow("later", ChatIndicator.AWAITING_INPUT, sleepUntilMs = 5_000),
        testRow("sooner", ChatIndicator.COMPLETED, unseen = true, sleepUntilMs = 1_000),
        testRow("gone", ChatIndicator.AWAITING_INPUT, archived = true),
    )

    @Test fun bucketsSortRowsByWhatTheyNeed() {
        val b = inboxBuckets(rows)
        assertEquals(listOf("ask"), b.needsYou.map { it.id })
        assertEquals(listOf("broke"), b.failed.map { it.id })
        assertEquals(listOf("done"), b.finished.map { it.id })
        assertEquals(listOf("sooner", "later"), b.snoozed.map { it.id })
        assertEquals(1, b.working)
        assertEquals(3, b.waiting)
    }

    @Test fun heldMarkReadLeavesFinished() {
        assertTrue(inboxBuckets(rows, heldSeen = setOf("done")).finished.isEmpty())
    }

    @Test fun summaryCountsWhatNeedsYou() {
        assertEquals("1 needs you · 1 working · 2 snoozed", inboxSummary(inboxBuckets(rows)))
    }

    @Test fun morningPresetsIncludeThisEvening() {
        val now = ZonedDateTime.of(2026, 12, 10, 10, 0, 0, 0, ZoneId.of("UTC")) // a Thursday
        val titles = snoozePresets(now).map { it.title }
        assertEquals(listOf("In 1 hour", "In 3 hours", "This evening", "Tomorrow", "Next week"), titles)
        val nextWeek = snoozePresets(now).last()
        assertEquals(ZonedDateTime.of(2026, 12, 14, 9, 0, 0, 0, ZoneId.of("UTC")).toInstant().toEpochMilli(), nextWeek.untilMs)
    }

    @Test fun nightPresetsDropThisEvening() {
        val now = ZonedDateTime.of(2026, 12, 10, 21, 0, 0, 0, ZoneId.of("UTC"))
        val titles = snoozePresets(now).map { it.title }
        assertFalse("This evening" in titles)
        assertTrue(snoozePresets(now).zipWithNext().all { (a, b) -> a.untilMs < b.untilMs })
    }

    @Test fun wakesInRoundsUp() {
        assertEquals("1m", wakesIn(10_000, 0))
        assertEquals("20m", wakesIn(20 * 60_000L, 0))
        assertEquals("2h", wakesIn(61 * 60_000L, 0))
        assertEquals("2d", wakesIn(25 * 3_600_000L, 0))
        assertEquals("1m", wakesIn(0, 5_000))
    }
}
