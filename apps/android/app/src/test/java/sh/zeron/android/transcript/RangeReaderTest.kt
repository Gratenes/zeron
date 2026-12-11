package sh.zeron.android.transcript

import kotlinx.coroutines.delay
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.Collections
import java.util.concurrent.atomic.AtomicInteger

class RangeReaderTest {
    private val body = ByteArray(1000) { (it % 251).toByte() }

    private class Calls {
        val asked: MutableList<Long> = Collections.synchronizedList(mutableListOf())
        val live = AtomicInteger()
        val most = AtomicInteger()
    }

    private fun source(calls: Calls, fail: (Long) -> Boolean = { false }) = VideoSource("dev/chat") { _, offset, length ->
        calls.asked += offset
        val now = calls.live.incrementAndGet()
        calls.most.accumulateAndGet(now) { a, b -> maxOf(a, b) }
        try {
            delay(5)
            if (fail(offset)) throw RuntimeException("relay went away")
            val end = minOf(body.size.toLong(), offset + length).toInt()
            RangeBytes(body.copyOfRange(offset.toInt(), end), offset, body.size.toLong())
        } finally {
            calls.live.decrementAndGet()
        }
    }

    private fun drain(reader: RangeReader, step: Int = 37): ByteArray {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(step)
        while (true) {
            val n = reader.read(buf, 0, buf.size)
            if (n < 0) break
            out.write(buf, 0, n)
        }
        return out.toByteArray()
    }

    @Test fun theWholeVideoArrivesInAlignedChunksAFewAtATime() {
        val calls = Calls()
        val reader = RangeReader(source(calls), "/v.mp4", body.size.toLong(), chunk = 100, inFlight = 3)
        assertEquals(1000L, reader.open(0, null))
        assertArrayEquals(body, drain(reader))
        reader.close()
        assertEquals((0L until 1000L step 100).toList(), calls.asked.sorted())
        assertEquals("each chunk is asked for once", calls.asked.size, calls.asked.toSet().size)
        assertTrue("at most 3 in flight, saw ${calls.most.get()}", calls.most.get() <= 3)
    }

    @Test fun aSeekReadsFromTheChunkHoldingIt() {
        val calls = Calls()
        val reader = RangeReader(source(calls), "/v.mp4", body.size.toLong(), chunk = 100, inFlight = 2)
        assertEquals(50L, reader.open(950, null))
        assertArrayEquals(body.copyOfRange(950, 1000), drain(reader))
        assertEquals(listOf(900L), calls.asked.toList())
        assertEquals(30L, reader.open(420, 30))
        assertArrayEquals(body.copyOfRange(420, 450), drain(reader, step = 7))
        reader.close()
    }

    @Test fun aFailedChunkIsAnIoErrorAndCanBeRetried() {
        val calls = Calls()
        var broken = true
        val reader = RangeReader(source(calls) { it == 100L && broken }, "/v.mp4", body.size.toLong(), chunk = 100, inFlight = 2)
        reader.open(0, null)
        val buf = ByteArray(100)
        assertEquals(100, reader.read(buf, 0, 100))
        try {
            reader.read(buf, 0, 100)
            fail("expected an IOException")
        } catch (e: IOException) {
            assertTrue(e.message!!.contains("relay went away"))
        }
        broken = false
        assertEquals(100, reader.read(buf, 0, 100))
        assertArrayEquals(body.copyOfRange(100, 200), buf)
        reader.close()
    }
}
