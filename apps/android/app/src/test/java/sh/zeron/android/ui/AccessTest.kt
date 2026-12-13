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
