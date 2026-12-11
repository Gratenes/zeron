package sh.zeron.android.transcript

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AnimatedImagesTest {
    private fun bytes(vararg b: Int) = ByteArray(b.size) { b[it].toByte() }

    private fun ascii(s: String) = s.toByteArray(Charsets.US_ASCII)

    private val header = ascii("GIF89a") + bytes(1, 0, 1, 0, 0x80, 0, 0) + bytes(0, 0, 0, 255, 255, 255)
    private val loop = bytes(0x21, 0xFF, 0x0B) + ascii("NETSCAPE2.0") + bytes(0x03, 0x01, 0x00, 0x00, 0x00)
    private val frame = bytes(0x21, 0xF9, 0x04, 0x04, 0x0A, 0x00, 0x00, 0x00) +
        bytes(0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x00) + bytes(0x02, 0x02, 0x44, 0x01, 0x00)
    private val trailer = bytes(0x3B)

    @Test
    fun aGifWithTwoFramesAnimates() {
        assertTrue(AnimatedImages.isAnimated(header + loop + frame + frame + trailer))
    }

    @Test
    fun aGifWithOneFrameIsStill() {
        assertFalse(AnimatedImages.isAnimated(header + frame + trailer))
    }

    @Test
    fun aStillGifWhoseCommentHoldsImageSeparatorsIsStill() {
        val comment = bytes(0x21, 0xFE, 0x04, 0x2C, 0x2C, 0x2C, 0x2C, 0x00)
        assertFalse(AnimatedImages.isAnimated(header + comment + frame + trailer))
    }

    @Test
    fun aGifWithALocalColorTableIsWalkedFrameByFrame() {
        val local = bytes(0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x80, 0x2C, 0x2C, 0x2C, 0x2C, 0x2C, 0x2C) +
            bytes(0x02, 0x02, 0x44, 0x01, 0x00)
        assertFalse(AnimatedImages.isAnimated(header + local + trailer))
        assertTrue(AnimatedImages.isAnimated(header + local + local + trailer))
    }

    @Test
    fun aTruncatedGifCountsTheFramesItHas() {
        val whole = header + frame + frame + trailer
        assertTrue(AnimatedImages.isAnimated(whole.copyOf(whole.size - 3)))
        assertFalse(AnimatedImages.isAnimated(whole.copyOf(header.size + 4)))
    }

    private fun webp(flags: Int): ByteArray {
        val vp8x = ascii("VP8X") + bytes(10, 0, 0, 0, flags, 0, 0, 0, 0, 0, 0, 0, 0, 0)
        val body = ascii("WEBP") + vp8x
        val size = body.size
        return ascii("RIFF") + bytes(size and 0xFF, (size shr 8) and 0xFF, 0, 0) + body
    }

    @Test
    fun anAnimatedWebpAnimates() {
        assertTrue(AnimatedImages.isAnimated(webp(0x02)))
    }

    @Test
    fun aStillWebpIsStill() {
        assertFalse(AnimatedImages.isAnimated(webp(0x10)))
        val lossy = ascii("RIFF") + bytes(12, 0, 0, 0) + ascii("WEBPVP8 ") + bytes(0, 0, 0, 0)
        assertFalse(AnimatedImages.isAnimated(lossy))
    }

    private fun fixture(name: String): ByteArray =
        requireNotNull(javaClass.getResourceAsStream("/images/$name")) { name }.use { it.readBytes() }

    @Test
    fun filesFromARealEncoderAreSortedByWhetherTheyPlay() {
        assertTrue(AnimatedImages.isAnimated(fixture("animated.gif")))
        assertTrue(AnimatedImages.isAnimated(fixture("animated.webp")))
        assertFalse(AnimatedImages.isAnimated(fixture("still.gif")))
        assertFalse(AnimatedImages.isAnimated(fixture("still.webp")))
        assertFalse(AnimatedImages.isAnimated(fixture("still.png")))
    }

    @Test
    fun otherFormatsAreStill() {
        assertFalse(AnimatedImages.isAnimated(bytes(0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)))
        assertFalse(AnimatedImages.isAnimated(bytes(0xFF, 0xD8, 0xFF, 0xE0)))
        assertFalse(AnimatedImages.isAnimated(ByteArray(0)))
    }
}
