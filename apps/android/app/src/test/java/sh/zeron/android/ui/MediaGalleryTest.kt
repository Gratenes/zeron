package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.zeron_core.MediaItem
import uniffi.zeron_core.MediaVideo

class MediaGalleryTest {
    private val media = listOf(
        MediaItem(1uL, "/u/one.png", null),
        MediaItem(2uL, "/u/poster.jpg", MediaVideo("/u/clip.mp4", "video/mp4", 2048uL, 4000uL, 16f / 9f)),
        MediaItem(3uL, "/u/three.png", null),
    )

    @Test
    fun opensAtTheTappedItem() {
        val gallery = MediaGallery.open(media, "/u/poster.jpg")
        assertEquals(3, gallery.items.size)
        assertEquals(1, gallery.start)
    }

    @Test
    fun anImageNotInTheTranscriptOpensAlone() {
        val gallery = MediaGallery.open(media, "/u/linked.png")
        assertEquals(listOf("/u/linked.png"), gallery.items.map { it.reference })
        assertEquals(0, gallery.start)
    }
}
