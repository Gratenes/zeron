package sh.zeron.android.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsSearchTest {
    private val text = "Text size Chat font size zoom bigger smaller"

    @Test
    fun everyWordMustAppearInAnyCase() {
        assertTrue(settingMatches("FONT", text))
        assertTrue(settingMatches("  chat   zoom ", text))
        assertTrue(settingMatches("big", text))
        assertFalse(settingMatches("font dark", text))
    }

    @Test
    fun aBlankQueryMatchesNothing() {
        assertFalse(settingMatches("", text))
        assertFalse(settingMatches("   ", text))
    }
}
