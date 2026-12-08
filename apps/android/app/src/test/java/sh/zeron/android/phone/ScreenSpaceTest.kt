package sh.zeron.android.phone

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenSpaceTest {
    /** The real incident: a 1080×2412 screen, screenshot 573×1280. */
    private val shot = ScreenSpace.Shot(573, 1280, 1080, 2412, at = 1_000)

    @Test fun scaleIsScreenPixelsPerScreenshotPixel() = assertEquals(1.885f, shot.scale, 0.001f)

    @Test fun aScreenshotPointIsScaledUpToTheScreen() {
        val (x, y) = ScreenSpace.toScreen(286.5f, 640f, shot)
        assertEquals(540f, x, 0.5f)
        assertEquals(1206f, y, 0.5f)
    }

    @Test fun anUnscaledScreenshotChangesNothing() {
        val same = ScreenSpace.Shot(1080, 2412, 1080, 2412, at = 0)
        assertEquals(100f to 200f, ScreenSpace.toScreen(100f, 200f, same))
    }

    @Test fun aPointThatFitsTheSmallPictureLooksLikeScreenshotSpace() {
        assertTrue(ScreenSpace.looksLikeScreenshotSpace(300f, 700f, shot, now = 60_000))
        // Past the picture's own size it can only be a screen pixel.
        assertFalse(ScreenSpace.looksLikeScreenshotSpace(900f, 2000f, shot, now = 60_000))
    }

    @Test fun anOldOrUnscaledScreenshotRaisesNoWarning() {
        assertFalse(ScreenSpace.looksLikeScreenshotSpace(300f, 700f, shot, now = 1_000 + ScreenSpace.FRESH_MS + 1))
        assertFalse(ScreenSpace.looksLikeScreenshotSpace(300f, 700f, ScreenSpace.Shot(1080, 2412, 1080, 2412, 0), now = 1))
        assertFalse(ScreenSpace.looksLikeScreenshotSpace(300f, 700f, null, now = 1))
    }

    @Test fun theKeyboardBoundsCatchAPointOnTheMicKey() {
        // The keyboard's bottom 900 px; the mic key sat near the right of its top row.
        val ime = intArrayOf(0, 1512, 1080, 2412)
        assertTrue(ScreenSpace.inside(1000f, 1600f, ime))
        assertFalse(ScreenSpace.inside(1000f, 1000f, ime))
        assertFalse(ScreenSpace.inside(1000f, 1600f, null))
    }

    @Test fun onlySendButtonsInMessagingAppsAreGuarded() {
        for (l in listOf("Send", "send message", "Send SMS", "Send RCS message", "Send MMS", "Reply", "Post")) assertTrue(l, MessagingGuard.isSendLabel(l))
        for (l in listOf("Send attachment", "Send money", "Sender", "Resend", "Add attachment", "", "Voice input")) assertFalse(l, MessagingGuard.isSendLabel(l))
        assertTrue(MessagingGuard.isMessagingApp("com.google.android.apps.messaging"))
        assertFalse(MessagingGuard.isMessagingApp("com.android.settings"))
    }
}
