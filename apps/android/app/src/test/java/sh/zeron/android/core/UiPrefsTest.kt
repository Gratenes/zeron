package sh.zeron.android.core

import org.junit.Assert.assertEquals
import org.junit.Test

class UiPrefsTest {
    @Test fun masksAllButTheFirstLetterAndDomain() {
        assertEquals("j•••@example.com", maskEmail("jane.doe@example.com"))
    }

    @Test fun leavesNonEmailsAlone() {
        assertEquals("API key", maskEmail("API key"))
        assertEquals("@handle", maskEmail("@handle"))
    }
}
