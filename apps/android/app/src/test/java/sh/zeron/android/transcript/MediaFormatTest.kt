package sh.zeron.android.transcript

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MediaFormatTest {
    @Test
    fun durationsAndPlayheadsLineUp() {
        assertEquals("0:42", MediaFormat.duration(42_900))
        assertEquals("12:05", MediaFormat.duration(725_000))
        assertEquals("1:02:09", MediaFormat.duration(3_729_000))
        assertEquals("0:00", MediaFormat.duration(-5))
        assertEquals("0:12", MediaFormat.position(12_000, 42_000))
        assertEquals("0:05:12", MediaFormat.position(312_000, 3_729_000))
        assertEquals("1:00:01", MediaFormat.position(3_601_000, 3_729_000))
        assertEquals("0:12", MediaFormat.position(12_000, null))
    }

    @Test
    fun sizesReadLikeFiles() {
        assertEquals("1 KB", MediaFormat.size(10))
        assertEquals("880 KB", MediaFormat.size(880L * 1024))
        assertEquals("12.4 MB", MediaFormat.size((12.4 * 1048576).toLong()))
        assertEquals("1.5 GB", MediaFormat.size(3L shl 29))
    }

    @Test
    fun speedsReadAsMultipliers() {
        assertEquals(listOf("0.5×", "0.75×", "1×", "1.25×", "1.5×", "2×"), MediaFormat.SPEEDS.map(MediaFormat::speedChip))
        assertEquals("Normal", MediaFormat.speedLabel(1f))
        assertEquals("2×", MediaFormat.speedLabel(2f))
    }

    @Test
    fun skipsStayInsideTheClip() {
        assertEquals(0L, MediaFormat.seek(4_000, -MediaFormat.SKIP_MS, 42_000))
        assertEquals(42_000L, MediaFormat.seek(38_000, MediaFormat.SKIP_MS, 42_000))
        assertEquals(25_000L, MediaFormat.seek(15_000, MediaFormat.SKIP_MS, 42_000))
        assertEquals(60_000L, MediaFormat.seek(50_000, MediaFormat.SKIP_MS, null))
        assertEquals("\u221210 s", MediaFormat.skipLabel(-10_000))
        assertEquals("+30 s", MediaFormat.skipLabel(30_000))
    }

    @Test
    fun scrubbingMapsTheTouchToTheClip() {
        assertEquals(21_000L, MediaFormat.scrub(150f, 300f, 42_000))
        assertEquals(0L, MediaFormat.scrub(-20f, 300f, 42_000))
        assertEquals(42_000L, MediaFormat.scrub(400f, 300f, 42_000))
        assertEquals(0L, MediaFormat.scrub(100f, 0f, 42_000))
    }

    @Test
    fun onlyAClipOfAnotherShapeIsLetterboxed() {
        assertFalse(MediaFormat.letterboxed(16f / 9f, 16f / 9f))
        assertFalse(MediaFormat.letterboxed(1.76f, 16f / 9f))
        assertTrue(MediaFormat.letterboxed(380f / 440f, 9f / 16f))
    }

    @Test
    fun playbackProblemsNameTheCause() {
        assertTrue(MediaFormat.playbackProblem(2001, "video/mp4").contains("offline"))
        assertEquals("The file looks damaged or unfinished.", MediaFormat.playbackProblem(3001, "video/mp4"))
        assertEquals("This phone can't play QUICKTIME video.", MediaFormat.playbackProblem(4005, "video/quicktime"))
        assertEquals("Something went wrong while playing it.", MediaFormat.playbackProblem(1000, "video/mp4"))
    }

    @Test
    fun namesDropTheUploadId() {
        assertEquals("veil-fade.mp4", MediaFormat.name("/Users/me/Movies/veil-fade.mp4"))
        assertEquals("shot.png", MediaFormat.name("/tmp/uploads/ab12cd34-shot.png"))
        assertEquals("clip.mp4", MediaFormat.name("C:\\Users\\me\\clip.mp4"))
        assertEquals("2 of 5", MediaFormat.counter(1, 5))
        assertNull(MediaFormat.counter(0, 1))
    }
}
