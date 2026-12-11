package sh.zeron.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ImageAutoLoadTest {
    @Test
    fun unmeteredNetworksLoadEverything() {
        assertNull(autoLoadCap(metered = false, tapped = false))
    }

    @Test
    fun meteredNetworksCapAutomaticLoadsAtTwoMegabytes() {
        assertEquals((2L * 1024 * 1024).toULong(), autoLoadCap(metered = true, tapped = false))
    }

    @Test
    fun aTapLoadsWhateverTheNetwork() {
        assertNull(autoLoadCap(metered = true, tapped = true))
    }

    @Test
    fun theTapLabelShowsTheSizeWhenKnown() {
        assertEquals("Tap to load · 3.4 MB", tapToLoadLabel(3_565_158))
        assertEquals("Tap to load · 12 MB", tapToLoadLabel(12L * 1024 * 1024 + 5))
        assertEquals("Tap to load", tapToLoadLabel(null))
    }
}
