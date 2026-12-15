package sh.zeron.android.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class EnterSendsTest {
    @Test fun aKeyboardEnterSendsWhenOn() = assertTrue(enterSends(on = true, shift = false, virtualKeyboard = false))
    @Test fun offKeepsEnterForNewLines() = assertFalse(enterSends(on = false, shift = false, virtualKeyboard = false))
    @Test fun shiftEnterAddsALine() = assertFalse(enterSends(on = true, shift = true, virtualKeyboard = false))
    @Test fun onScreenKeyboardsNeverSend() = assertFalse(enterSends(on = true, shift = false, virtualKeyboard = true))
}
