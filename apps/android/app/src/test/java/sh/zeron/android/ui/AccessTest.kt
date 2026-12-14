package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.zeron_core.AccessMode.AUTO
import uniffi.zeron_core.AccessMode.AUTO_ACCEPT_EDITS
import uniffi.zeron_core.AccessMode.FULL_ACCESS
import uniffi.zeron_core.AccessMode.SUPERVISED

/** Mirrors `AccessMode::honored_by` in crates/proto. */
class AccessTest {
    @Test fun offeredModesRunAsChosen() {
        assertEquals(SUPERVISED, honoredAccess(SUPERVISED, listOf(SUPERVISED, FULL_ACCESS)))
        assertEquals(AUTO, honoredAccess(AUTO, listOf(SUPERVISED, AUTO_ACCEPT_EDITS, AUTO, FULL_ACCESS)))
    }

    @Test fun autoFallsBackToAskingModes() {
        assertEquals(AUTO_ACCEPT_EDITS, honoredAccess(AUTO, listOf(SUPERVISED, AUTO_ACCEPT_EDITS, FULL_ACCESS)))
        assertEquals(SUPERVISED, honoredAccess(AUTO, listOf(SUPERVISED, FULL_ACCESS)))
    }

    @Test fun askingModesUseAutoWhenOnlyItIsOffered() {
        assertEquals(AUTO, honoredAccess(SUPERVISED, listOf(AUTO, FULL_ACCESS)))
    }

    @Test fun otherwiseFullAccess() {
        assertEquals(FULL_ACCESS, honoredAccess(SUPERVISED, listOf(FULL_ACCESS)))
    }

    @Test fun unknownCatalogKeepsTheChoice() {
        assertEquals(SUPERVISED, honoredAccess(SUPERVISED, emptyList()))
    }
}

class RunwayTest {
    private val h = 3_600_000L
    private fun w(label: String, used: Float, resetsIn: Long?) = uniffi.zeron_core.UsageWindowInfo(label, used, resetsIn?.let { NOW + it })

    @Test fun fastUseFillsBeforeTheReset() {
        // 4h into a 5h session, 80% used: 20% left at 20%/h is an hour, the reset is in an hour too: on pace.
        assertEquals(null, runway(listOf(w("Session", 0.8f, 1 * h)), NOW))
        // 2h in, 80% used: 20% at 40%/h is 30 minutes, before the reset in 3h.
        val r = runway(listOf(w("Session", 0.8f, 3 * h)), NOW)!!
        assertEquals("Session", r.window)
        assertEquals(30 * 60_000.0, r.leftMs.toDouble(), 1_000.0)
        assertEquals("About 30 minutes", runwayLabel(r.leftMs))
    }

    @Test fun aFullWindowHasNoRunway() {
        assertEquals(0L, runway(listOf(w("Week", 1f, 48 * h)), NOW)!!.leftMs)
    }

    @Test fun tooEarlyOrUnknownSaysNothing() {
        assertEquals(null, runway(listOf(w("Session", 0.3f, 4 * h + 50 * 60_000L)), NOW))
        assertEquals(null, runway(listOf(w("Opus", 0.9f, 2 * h)), NOW))
        assertEquals(null, runway(listOf(w("Session", 0.9f, null)), NOW))
    }

    @Test fun theWindowThatFillsFirstWins() {
        val r = runway(listOf(w("Week", 0.9f, 24 * h), w("Session", 0.8f, 3 * h)), NOW)!!
        assertEquals("Session", r.window)
    }

    @Test fun labels() {
        assertEquals("About 2 hours", runwayLabel(100 * 60_000L))
        assertEquals("About 3 days", runwayLabel(3 * 24 * h))
    }

    private companion object { const val NOW = 1_800_000_000_000L }
}
