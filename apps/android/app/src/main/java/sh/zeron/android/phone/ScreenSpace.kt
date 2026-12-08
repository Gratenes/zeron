package sh.zeron.android.phone

/**
 * Coordinates for taps. A screenshot is downscaled (a 1080×2412 screen comes back 573×1280), so a point read off it is
 * not a screen pixel: it has to be scaled up before the phone taps it. Pure, so it is tested without Android.
 */
object ScreenSpace {
    /** The last screenshot: its own size and the screen's, and when it was taken. */
    class Shot(val width: Int, val height: Int, val screenWidth: Int, val screenHeight: Int, val at: Long) {
        /** Screen pixels per screenshot pixel (1.0 when the screenshot was not scaled). */
        val scale: Float get() = if (width > 0) screenWidth.toFloat() / width else 1f
    }

    const val FRESH_MS = 10 * 60_000L

    /** A point in screenshot space moved to the screen. */
    fun toScreen(x: Float, y: Float, shot: Shot): Pair<Float, Float> = (x * shot.screenWidth / shot.width) to (y * shot.screenHeight / shot.height)

    /**
     * Whether a point given in screen pixels (no `space`) looks like one read off the last screenshot: that screenshot
     * was scaled down, is recent, and the point fits inside its smaller picture.
     */
    fun looksLikeScreenshotSpace(x: Float, y: Float, shot: Shot?, now: Long): Boolean =
        shot != null && now - shot.at <= FRESH_MS && shot.scale > 1.05f && x <= shot.width && y <= shot.height

    fun inside(x: Float, y: Float, bounds: IntArray?): Boolean =
        bounds != null && bounds.size == 4 && x >= bounds[0] && x <= bounds[2] && y >= bounds[1] && y <= bounds[3]
}

/** Which taps are "send" in a messaging app, for the optional question before an agent sends by the screen. */
object MessagingGuard {
    val APPS = setOf(
        "com.google.android.apps.messaging", "com.samsung.android.messaging", "com.whatsapp", "com.whatsapp.w4b",
        "org.telegram.messenger", "org.thoughtcrime.securesms", "com.discord", "com.Slack", "com.facebook.orca",
        "com.instagram.android", "com.twitter.android", "com.google.android.apps.dynamite", "com.microsoft.teams",
    )

    private val SEND = Regex("^(send|post|reply)( (message|sms|mms|rcs|chat|text|reply))*$", RegexOption.IGNORE_CASE)

    fun isMessagingApp(pkg: String?): Boolean = pkg != null && pkg in APPS

    /** A button label that sends what is typed (not "Send attachment", "Send money", …). */
    fun isSendLabel(label: String?): Boolean = label != null && SEND.matches(label.trim())
}
