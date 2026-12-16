package sh.zeron.android.transcript

import kotlin.math.abs

/** Fork (video player): the small pure rules behind the inline video card and the media viewer. */
object MediaFormat {
    /** Playback speeds the viewer offers, slowest first. */
    val SPEEDS = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

    /** How far a skip button or a double-tap moves, in milliseconds. */
    const val SKIP_MS = 10_000L

    /** "0:42", "12:05", "1:02:09". */
    fun duration(ms: Long): String {
        val s = maxOf(0L, ms) / 1000
        return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
    }

    /** The playhead, with as many fields as [total] needs so the two labels line up: "0:05:12" next to "1:02:09". */
    fun position(ms: Long, total: Long?): String {
        val text = duration(ms)
        if (total == null || total < 3600_000 || ms >= 3600_000) return text
        return "0:" + text.padStart(5, '0')
    }

    /** "880 KB", "12.4 MB", "1.2 GB". */
    fun size(bytes: Long): String = when {
        bytes >= 1L shl 30 -> "%.1f GB".format(bytes / 1073741824.0)
        bytes >= 1L shl 20 -> "%.1f MB".format(bytes / 1048576.0)
        else -> "${(bytes + 1023) / 1024} KB"
    }

    /** The speed pill: "1×", "1.5×", "0.75×". */
    fun speedChip(speed: Float): String = (if (speed % 1f == 0f) speed.toInt().toString() else speed.toString()) + "×"

    /** A row in the speed menu: "Normal" for 1×. */
    fun speedLabel(speed: Float): String = if (speed == 1f) "Normal" else speedChip(speed)

    /** Where a skip of [delta] lands: never before the start, and never past the end when the length is known. */
    fun seek(position: Long, delta: Long, duration: Long?): Long {
        val target = maxOf(0L, position + delta)
        return if (duration != null && duration > 0) minOf(target, duration) else target
    }

    /** The playhead for a touch at [x] on a scrubber [width] wide. */
    fun scrub(x: Float, width: Float, duration: Long): Long {
        if (width <= 0f || duration <= 0) return 0
        return ((x / width).coerceIn(0f, 1f) * duration).toLong()
    }

    /** Whether a clip of [clipAspect] (width over height) leaves bars in a box of [boxAspect], so the card fills them with a blur. */
    fun letterboxed(boxAspect: Float, clipAspect: Float): Boolean = abs(boxAspect - clipAspect) / clipAspect > 0.04f

    /** A file's name from its path on the computer, without the upload id an attachment gets ("ab12cd34-shot.png" → "shot.png"). */
    fun name(path: String): String {
        val base = path.trimEnd('/').substringAfterLast('/').substringAfterLast('\\')
        val upload = Regex("^(?:img_)?[0-9a-f]{8}-(.+)$").find(base)
        return upload?.groupValues?.get(1) ?: base
    }

    /** "2 of 5"; nothing for a single item. */
    fun counter(index: Int, count: Int): String? = if (count > 1) "${index + 1} of $count" else null

    /**
     * What went wrong, for a Media3 PlaybackException's error code: reading it (2xxx, which is
     * the relay or the computer), its file (3xxx), or decoding it on this phone (4xxx).
     */
    fun playbackProblem(code: Int, mimeType: String): String = when (code) {
        in 2000..2999 -> "The computer with this chat didn't send it. It may be offline or asleep."
        in 3000..3999 -> "The file looks damaged or unfinished."
        in 4000..4999 -> "This phone can't play ${mimeType.substringAfter('/').uppercase()} video."
        else -> "Something went wrong while playing it."
    }

    /** The label on a double-tap seek: "−10 s", "+30 s". */
    fun skipLabel(ms: Long): String = (if (ms < 0) "−" else "+") + "${abs(ms) / 1000} s"
}
