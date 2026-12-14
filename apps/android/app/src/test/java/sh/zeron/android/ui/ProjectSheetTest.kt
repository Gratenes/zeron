package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ProjectSheetTest {
    @Test
    fun oneCheckoutNamesItsSessions() {
        assertEquals(
            "Removes edge. Its 2 sessions are deleted too. The folder on the device isn't touched.",
            removeProjectWarning("edge", 1, 2),
        )
    }

    @Test
    fun severalCheckoutsSayAllDevices() {
        assertEquals(
            "Removes zeron from all 2 devices. Its 1 session is deleted too. The folder on the device isn't touched.",
            removeProjectWarning("zeron", 2, 1),
        )
    }

    @Test
    fun noSessions() {
        assertEquals(
            "Removes blog. It has no sessions. The folder on the device isn't touched.",
            removeProjectWarning("blog", 1, 0),
        )
    }
}
