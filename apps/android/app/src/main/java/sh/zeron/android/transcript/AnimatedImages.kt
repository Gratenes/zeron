package sh.zeron.android.transcript

import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.graphics.painter.Painter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.roundToInt

class ChatImage(val still: ImageBitmap, val animation: ByteArray?) {
    val mimeType: String
        get() = when {
            animation == null -> "image/png"
            animation.size >= 3 && animation[0] == 'G'.code.toByte() -> "image/gif"
            else -> "image/webp"
        }
}

object AnimatedImages {
    fun decode(bytes: ByteArray): ChatImage? {
        val still = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap() ?: return null
        return ChatImage(still, bytes.takeIf { isAnimated(it) })
    }

    fun isAnimated(bytes: ByteArray): Boolean = when {
        startsWith(bytes, 0, "GIF8") -> gifFrames(bytes, 2) >= 2
        startsWith(bytes, 0, "RIFF") && startsWith(bytes, 8, "WEBPVP8X") -> bytes.size > 20 && bytes[20].toInt() and 0x02 != 0
        else -> false
    }

    private fun startsWith(bytes: ByteArray, at: Int, tag: String): Boolean =
        bytes.size >= at + tag.length && tag.indices.all { bytes[at + it] == tag[it].code.toByte() }

    private fun gifFrames(b: ByteArray, enough: Int): Int {
        fun u(i: Int) = b[i].toInt() and 0xFF
        fun skipSubBlocks(from: Int): Int {
            var i = from
            while (i < b.size) {
                val n = u(i)
                if (n == 0) return i + 1
                i += n + 1
            }
            return b.size
        }
        if (b.size < 13) return 0
        var i = 13
        if (u(10) and 0x80 != 0) i += 3 * (1 shl ((u(10) and 0x07) + 1))
        var frames = 0
        while (i < b.size && frames < enough) {
            when (u(i)) {
                0x2C -> {
                    if (i + 10 > b.size) break
                    val packed = u(i + 9)
                    i += 10
                    if (packed and 0x80 != 0) i += 3 * (1 shl ((packed and 0x07) + 1))
                    if (i >= b.size) break
                    i = skipSubBlocks(i + 1)
                    frames++
                }
                0x21 -> i = skipSubBlocks(i + 2)
                else -> break
            }
        }
        return frames
    }

    suspend fun drawable(bytes: ByteArray, maxSide: Int?): AnimatedImageDrawable? = withContext(Dispatchers.Default) {
        runCatching {
            ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
                val side = max(info.size.width, info.size.height)
                if (maxSide != null && side > maxSide) decoder.setTargetSampleSize(Integer.highestOneBit(side / maxSide).coerceAtLeast(1))
            } as? AnimatedImageDrawable
        }.getOrNull()
    }
}

@Composable
fun rememberChatImagePainter(image: ChatImage, maxSide: Int? = null): Painter {
    val still = remember(image) { BitmapPainter(image.still) }
    val bytes = image.animation ?: return still
    val drawable by produceState<AnimatedImageDrawable?>(null, image, maxSide) { value = AnimatedImages.drawable(bytes, maxSide) }
    val playing = drawable ?: return still
    return remember(playing) { AnimatedDrawablePainter(playing) }
}

private val mainHandler by lazy { Handler(Looper.getMainLooper()) }

private class AnimatedDrawablePainter(private val drawable: AnimatedImageDrawable) : Painter(), RememberObserver {
    private var frame by mutableIntStateOf(0)

    private val callback = object : Drawable.Callback {
        override fun invalidateDrawable(who: Drawable) {
            frame++
        }

        override fun scheduleDrawable(who: Drawable, what: Runnable, `when`: Long) {
            mainHandler.postAtTime(what, `when`.coerceAtLeast(SystemClock.uptimeMillis()))
        }

        override fun unscheduleDrawable(who: Drawable, what: Runnable) {
            mainHandler.removeCallbacks(what)
        }
    }

    override val intrinsicSize: Size
        get() = Size(drawable.intrinsicWidth.toFloat(), drawable.intrinsicHeight.toFloat())

    override fun DrawScope.onDraw() {
        frame
        drawIntoCanvas { canvas ->
            drawable.setBounds(0, 0, size.width.roundToInt(), size.height.roundToInt())
            drawable.draw(canvas.nativeCanvas)
        }
    }

    override fun onRemembered() {
        drawable.callback = callback
        drawable.start()
    }

    override fun onForgotten() {
        drawable.stop()
        drawable.callback = null
    }

    override fun onAbandoned() = onForgotten()
}
