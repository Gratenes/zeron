package sh.zeron.android.transcript

import android.content.Context
import android.graphics.Bitmap
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import androidx.annotation.OptIn
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.util.UnstableApi
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.CacheWriter
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withContext
import uniffi.zeron_core.Widget
import uniffi.zeron_core.WidgetKind
import java.io.File
import java.io.IOException
import java.io.InterruptedIOException

/**
 * Fork (inline video): reads ranges of a video shown in a chat, from the device that holds
 * the chat (`ReadChatVideoRange` over the relay). [key] names the chat's device and chat, so
 * cached bytes never mix between chats.
 */
class VideoSource(
    val key: String,
    val read: suspend (path: String, offset: Long, length: Long) -> RangeBytes,
)

class RangeBytes(val data: ByteArray, val offset: Long, val size: Long)

/** Bytes per range call: 256 KiB, a few in flight, so no one relay frame is large. */
const val VIDEO_CHUNK = 256L * 1024
const val VIDEO_IN_FLIGHT = 3
private const val VIDEO_CACHE_BYTES = 512L * 1024 * 1024

@OptIn(UnstableApi::class)
object VideoCache {
    @Volatile private var cache: SimpleCache? = null

    fun get(context: Context): SimpleCache = cache ?: synchronized(this) {
        cache ?: SimpleCache(
            File(context.cacheDir, "zeron-video"),
            LeastRecentlyUsedCacheEvictor(VIDEO_CACHE_BYTES),
            StandaloneDatabaseProvider(context.applicationContext),
        ).also { cache = it }
    }
}

fun videoCacheKey(source: VideoSource, path: String, bytes: Long) = "${source.key}|$path|$bytes"

/**
 * The cache key of the clip the media viewer is playing. A card stops fetching that clip ahead
 * while it plays, so the two don't both pull it over the relay.
 */
object VideoPlaying {
    var key by mutableStateOf<String?>(null)
}

/** Whether the phone is on an unmetered network (Wi-Fi, Ethernet): only then do videos fetch on their own. */
fun unmetered(context: Context): Boolean {
    val cm = context.getSystemService(ConnectivityManager::class.java) ?: return false
    val caps = cm.getNetworkCapabilities(cm.activeNetwork) ?: return false
    return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
}

/**
 * Reads a video through [VideoSource] in aligned [chunk]-sized ranges, keeping up to
 * [inFlight] requested ahead of the read position. Blocking: it runs on a player's loader thread.
 */
class RangeReader(
    private val source: VideoSource,
    private val path: String,
    private val size: Long,
    private val chunk: Long = VIDEO_CHUNK,
    private val inFlight: Int = VIDEO_IN_FLIGHT,
) {
    private var position = 0L
    private var end = 0L
    private var scope: CoroutineScope? = null
    private val pending = HashMap<Long, Deferred<ByteArray>>()

    /** Starts reading at [from], up to [length] bytes (all the rest when null). Returns the bytes left. */
    fun open(from: Long, length: Long?): Long {
        if (from > size) throw IOException("range starts past the video's end")
        position = from
        end = if (length != null) minOf(size, from + length) else size
        scope?.cancel()
        pending.clear()
        scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        prefetch()
        return end - position
    }

    private fun prefetch() {
        val scope = scope ?: return
        val first = position / chunk
        pending.keys.filter { it < first }.forEach { pending.remove(it)?.cancel() }
        for (i in 0 until inFlight) {
            val index = first + i
            val start = index * chunk
            if (start >= end) break
            pending.getOrPut(index) {
                scope.async {
                    val got = source.read(path, start, minOf(chunk, size - start))
                    if (got.offset != start) throw IOException("asked for byte $start, got ${got.offset}")
                    got.data
                }
            }
        }
    }

    /** Copies up to [length] bytes into [buffer]; -1 at the end. */
    fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (position >= end) return -1
        val index = position / chunk
        prefetch()
        val data = try {
            runBlocking { pending.getValue(index).await() }
        } catch (e: InterruptedException) {
            throw InterruptedIOException()
        } catch (e: IOException) {
            pending.remove(index)
            throw e
        } catch (e: Exception) {
            pending.remove(index)
            throw IOException("couldn't read the video: ${e.message}", e)
        }
        val within = (position - index * chunk).toInt()
        if (within >= data.size) throw IOException("the video ended early")
        val n = minOf(length.toLong(), (data.size - within).toLong(), end - position).toInt()
        System.arraycopy(data, within, buffer, offset, n)
        position += n
        if (index != (position / chunk)) pending.remove(index)
        return n
    }

    fun close() {
        scope?.cancel()
        scope = null
        pending.clear()
    }
}

/** A Media3 [DataSource] over [RangeReader]. */
@OptIn(UnstableApi::class)
class RangeDataSource(source: VideoSource, path: String, size: Long) : BaseDataSource(true) {
    private val reader = RangeReader(source, path, size)
    private var uri: Uri? = null
    private var opened = false

    override fun open(dataSpec: DataSpec): Long {
        transferInitializing(dataSpec)
        uri = dataSpec.uri
        val left = reader.open(dataSpec.position, dataSpec.length.takeIf { it != C.LENGTH_UNSET.toLong() })
        opened = true
        transferStarted(dataSpec)
        return left
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        val n = reader.read(buffer, offset, length)
        if (n < 0) return C.RESULT_END_OF_INPUT
        if (n > 0) bytesTransferred(n)
        return n
    }

    override fun getUri(): Uri? = uri

    override fun close() {
        reader.close()
        uri = null
        if (opened) {
            opened = false
            transferEnded()
        }
    }
}

@OptIn(UnstableApi::class)
internal fun cachedFactory(context: Context, source: VideoSource, path: String, bytes: Long, key: String): CacheDataSource.Factory =
    CacheDataSource.Factory()
        .setCache(VideoCache.get(context))
        .setCacheKeyFactory { key }
        .setUpstreamDataSourceFactory(DataSource.Factory { RangeDataSource(source, path, bytes) })
        .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)

internal fun videoUri(path: String): Uri = Uri.Builder().scheme("zeron-video").path(path).build()

/** A player for one chat video, reading through the cache and then the relay. */
@OptIn(UnstableApi::class)
internal fun videoPlayer(context: Context, source: VideoSource, path: String, mimeType: String, bytes: Long): ExoPlayer {
    val key = videoCacheKey(source, path, bytes)
    return ExoPlayer.Builder(context)
        .setMediaSourceFactory(DefaultMediaSourceFactory(context).setDataSourceFactory(cachedFactory(context, source, path, bytes, key)))
        .setSeekBackIncrementMs(MediaFormat.SKIP_MS)
        .setSeekForwardIncrementMs(MediaFormat.SKIP_MS)
        .build()
        .apply {
            setMediaItem(MediaItem.Builder().setUri(videoUri(path)).setCustomCacheKey(key).setMimeType(mimeType).build())
            prepare()
        }
}

/**
 * Copies a whole chat video into [out], from the cache where it has the bytes and over the
 * relay for the rest (which it caches too). Blocking; [progress] gets the fraction done.
 */
@OptIn(UnstableApi::class)
internal fun copyVideo(context: Context, source: VideoSource, path: String, bytes: Long, out: java.io.OutputStream, progress: (Float) -> Unit) {
    val key = videoCacheKey(source, path, bytes)
    val data = cachedFactory(context, source, path, bytes, key).createDataSource()
    data.open(DataSpec.Builder().setUri(videoUri(path)).setKey(key).build())
    try {
        val buffer = ByteArray(64 * 1024)
        var done = 0L
        while (true) {
            if (Thread.interrupted()) throw InterruptedIOException()
            val n = data.read(buffer, 0, buffer.size)
            if (n == C.RESULT_END_OF_INPUT) break
            out.write(buffer, 0, n)
            done += n
            progress(if (bytes > 0) (done.toFloat() / bytes).coerceAtMost(1f) else 0f)
        }
    } finally {
        data.close()
    }
}

/**
 * Fork (inline video): a chat video as a card the width of the message: the poster, a play
 * button, and the clip's length and size. A clip of another shape (a portrait phone video) sits
 * over a blurred copy of itself. Tapping opens the media viewer, which plays it.
 */
@OptIn(UnstableApi::class)
@Composable
fun VideoWidget(kind: WidgetKind.Video, w: Widget, actions: TranscriptActions) {
    val context = LocalContext.current
    val source = actions.video
    val bytes = kind.bytes.toLong()
    val key = source?.let { videoCacheKey(it, kind.path, bytes) }
    // The poster is a small still; if a metered link defers it, the dark frame with its
    // play button stands in, and a tap still plays.
    val poster by produceState<ChatImage?>(null, kind.poster) {
        value = (actions.loadImage(kind.poster, false) as? ImageLoad.Ready)?.image
    }
    // On Wi-Fi the clip fetches ahead into the cache, so it starts at once when opened.
    var fetched by remember(key) { mutableStateOf<Float?>(null) }
    val open = key != null && VideoPlaying.key == key
    LaunchedEffect(key, open) {
        if (key == null || open || !unmetered(context)) return@LaunchedEffect
        val cache = VideoCache.get(context)
        if (withContext(Dispatchers.IO) { cache.getCachedBytes(key, 0, bytes) } >= bytes) return@LaunchedEffect
        val upstream = cachedFactory(context, source, kind.path, bytes, key).createDataSource()
        val spec = DataSpec.Builder().setUri(videoUri(kind.path)).setKey(key).build()
        val writer = CacheWriter(upstream, spec, null) { _, done, _ -> fetched = if (bytes > 0) done.toFloat() / bytes else null }
        try {
            runInterruptible(Dispatchers.IO) { writer.cache() }
        } catch (e: IOException) {
            // Fetched when opened instead.
        } finally {
            writer.cancel()
            fetched = null
        }
    }
    val boxAspect = if (w.h > 0) w.w / w.h else 16f / 9f
    val compact = w.w < 220
    Box(
        Modifier
            .fillMaxSize()
            .clip(RoundedCornerShape(14.dp))
            .background(Color(0xFF0E0E12))
            .clickable(onClickLabel = "Play video") { actions.openImage(kind.poster) }
            .semantics { contentDescription = "Video, " + listOfNotNull(kind.durationMs?.let { MediaFormat.duration(it.toLong()) }, MediaFormat.size(bytes)).joinToString(", ") },
        contentAlignment = Alignment.Center,
    ) {
        poster?.let { image ->
            val painter = rememberChatImagePainter(image, maxSide = 1024)
            if (MediaFormat.letterboxed(boxAspect, kind.aspect)) {
                val backdrop = remember(image) { backdrop(image.still) }
                Image(BitmapPainter(backdrop, filterQuality = FilterQuality.Low), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.3f)))
                Image(painter, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
            } else {
                Image(painter, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            }
        }
        Box(
            Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .height(72.dp)
                .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.6f)))),
        )
        PlayDisc(size = if (compact) 48.dp else 64.dp, progress = fetched)
        Row(
            Modifier.align(Alignment.BottomStart).fillMaxWidth().padding(10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            kind.durationMs?.let { VideoChip(MediaFormat.duration(it.toLong()), mono = true) }
            VideoChip(fetched?.let { "Loading · ${(it * 100).toInt()}%" } ?: MediaFormat.size(bytes))
            Spacer(Modifier.weight(1f))
            if (!compact) {
                Text(
                    MediaFormat.name(kind.path),
                    color = Color.White.copy(alpha = 0.85f),
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
            }
        }
    }
}

/**
 * A blurred stand-in for [still]: the poster shrunk to a few pixels across, which smooth
 * upscaling turns into a soft wash. Made once, so it costs nothing per frame (a RenderEffect blur
 * redraws with the transcript, and isn't there before Android 12).
 */
private fun backdrop(still: ImageBitmap): ImageBitmap {
    val source = still.asAndroidBitmap()
    val w = 12
    val h = maxOf(1, w * source.height / maxOf(1, source.width))
    val mid = Bitmap.createScaledBitmap(source, w * 6, h * 6, true)
    return Bitmap.createScaledBitmap(mid, w, h, true).also { if (mid !== source) mid.recycle() }.asImageBitmap()
}

/** The white play button on a video, with a ring while the clip fetches ahead. */
@Composable
internal fun PlayDisc(size: Dp, progress: Float? = null, playing: Boolean = false, modifier: Modifier = Modifier) {
    Box(modifier.size(size), contentAlignment = Alignment.Center) {
        Box(
            Modifier.fillMaxSize().shadow(12.dp, CircleShape).clip(CircleShape).background(Color.White.copy(alpha = 0.96f)),
            contentAlignment = Alignment.Center,
        ) { PlayGlyph(playing, Color(0xFF15131C), Modifier.size(size * 0.36f)) }
        if (progress != null) {
            CircularProgressIndicator(
                progress = { progress.coerceIn(0.02f, 1f) },
                modifier = Modifier.fillMaxSize().padding(3.dp),
                color = Color(0xFF8B7CF6),
                trackColor = Color.Transparent,
                strokeWidth = 3.dp,
            )
        }
    }
}

/** A filled play triangle, or a pause glyph when [playing]. */
@Composable
internal fun PlayGlyph(playing: Boolean, color: Color, modifier: Modifier) {
    Canvas(modifier) {
        if (playing) {
            val bar = size.width * 0.3f
            val r = CornerRadius(bar * 0.3f)
            drawRoundRect(color, Offset(size.width * 0.12f, 0f), Size(bar, size.height), r)
            drawRoundRect(color, Offset(size.width * 0.88f - bar, 0f), Size(bar, size.height), r)
        } else {
            val p = Path().apply {
                moveTo(size.width * 0.2f, size.height * 0.04f)
                lineTo(size.width * 0.98f, size.height / 2)
                lineTo(size.width * 0.2f, size.height * 0.96f)
                close()
            }
            drawPath(p, color)
            drawPath(p, color, style = Stroke(size.width * 0.1f, join = StrokeJoin.Round))
        }
    }
}

@Composable
private fun VideoChip(text: String, mono: Boolean = false) {
    Text(
        text,
        color = Color.White,
        style = MaterialTheme.typography.labelSmall.let { if (mono) it.copy(fontFamily = sh.zeron.android.design.GeistMono) else it },
        fontSize = 11.sp,
        maxLines = 1,
        modifier = Modifier
            .clip(RoundedCornerShape(50))
            .background(Color.Black.copy(alpha = 0.55f))
            .padding(horizontal = 8.dp, vertical = 3.dp),
    )
}
