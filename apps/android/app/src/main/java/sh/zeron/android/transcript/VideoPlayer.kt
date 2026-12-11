package sh.zeron.android.transcript

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.view.ViewGroup
import androidx.annotation.OptIn
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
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
import androidx.media3.ui.PlayerView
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
private fun cachedFactory(context: Context, source: VideoSource, path: String, bytes: Long, key: String): CacheDataSource.Factory =
    CacheDataSource.Factory()
        .setCache(VideoCache.get(context))
        .setCacheKeyFactory { key }
        .setUpstreamDataSourceFactory(DataSource.Factory { RangeDataSource(source, path, bytes) })
        .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)

private fun videoUri(path: String): Uri = Uri.Builder().scheme("zeron-video").path(path).build()

private fun durationLabel(ms: Long): String {
    val s = ms / 1000
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}

private fun sizeLabel(bytes: Long): String = when {
    bytes >= 1024 * 1024 -> "%.1f MB".format(bytes / 1048576.0)
    else -> "${(bytes + 1023) / 1024} KB"
}

/** Fork (inline video): a poster that plays the clip in place when tapped. */
@OptIn(UnstableApi::class)
@Composable
fun VideoWidget(kind: WidgetKind.Video, w: Widget, actions: TranscriptActions) {
    val context = LocalContext.current
    val source = actions.video
    val bytes = kind.bytes.toLong()
    val key = source?.let { videoCacheKey(it, kind.path, bytes) }
    var playing by rememberSaveable(kind.path) { mutableStateOf(false) }
    var failed by remember(kind.path) { mutableStateOf<String?>(null) }
    // The poster is a small still; if a metered link defers it, the dark frame with its
    // play button stands in, and a tap still plays.
    val poster by produceState<ChatImage?>(null, kind.poster) {
        value = (actions.loadImage(kind.poster, false) as? ImageLoad.Ready)?.image
    }
    val cached by produceState(0L, key, playing) {
        if (key == null) return@produceState
        val cache = VideoCache.get(context)
        value = withContext(Dispatchers.IO) { cache.getCachedBytes(key, 0, bytes) }
        if (value < bytes && !playing && unmetered(context)) {
            val upstream = cachedFactory(context, source, kind.path, bytes, key).createDataSource()
            val spec = DataSpec.Builder().setUri(videoUri(kind.path)).setKey(key).build()
            val writer = CacheWriter(upstream, spec, null) { _, done, _ -> value = done }
            try {
                runInterruptible(Dispatchers.IO) { writer.cache() }
            } catch (e: IOException) {
                // Fetched on tap instead.
            } finally {
                writer.cancel()
            }
        }
    }
    val radius = if (minOf(w.w, w.h) > 120) 14.dp else 12.dp
    Box(
        Modifier.fillMaxSize().clip(RoundedCornerShape(radius)).background(Color.Black),
        contentAlignment = Alignment.Center,
    ) {
        if (playing && source != null && key != null) {
            InlinePlayer(context, source, kind, key) { failed = it; playing = false }
        } else {
            poster?.let { Image(rememberChatImagePainter(it, maxSide = 1024), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
            Box(
                Modifier.fillMaxSize().clickable(enabled = source != null, onClickLabel = "Play video") {
                    failed = null
                    playing = true
                },
                contentAlignment = Alignment.Center,
            ) {
                Box(Modifier.size(52.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.55f)), contentAlignment = Alignment.Center) {
                    Canvas(Modifier.size(20.dp).semantics { contentDescription = "Play" }) {
                        val p = Path().apply {
                            moveTo(size.width * 0.18f, 0f)
                            lineTo(size.width, size.height / 2)
                            lineTo(size.width * 0.18f, size.height)
                            close()
                        }
                        drawPath(p, Color.White)
                    }
                }
            }
            val parts = buildList {
                kind.durationMs?.let { add(durationLabel(it.toLong())) }
                add(sizeLabel(bytes))
                if (cached in 1 until bytes) add("${cached * 100 / bytes}%")
                failed?.let { add(it) }
            }
            Text(
                parts.joinToString(" · "),
                color = Color.White,
                fontSize = 11.sp,
                style = MaterialTheme.typography.labelSmall,
                modifier = Modifier
                    .align(Alignment.BottomStart)
                    .padding(8.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .background(Color.Black.copy(alpha = 0.55f))
                    .padding(horizontal = 6.dp, vertical = 2.dp),
            )
        }
    }
}

@OptIn(UnstableApi::class)
@Composable
private fun InlinePlayer(context: Context, source: VideoSource, kind: WidgetKind.Video, key: String, onError: (String) -> Unit) {
    val player = remember(key) {
        val factory = cachedFactory(context, source, kind.path, kind.bytes.toLong(), key)
        ExoPlayer.Builder(context)
            .setMediaSourceFactory(DefaultMediaSourceFactory(context).setDataSourceFactory(factory))
            .build()
            .apply {
                setMediaItem(
                    MediaItem.Builder()
                        .setUri(videoUri(kind.path))
                        .setCustomCacheKey(key)
                        .setMimeType(kind.mimeType)
                        .build(),
                )
                prepare()
                playWhenReady = true
            }
    }
    DisposableEffect(player) {
        val listener = object : androidx.media3.common.Player.Listener {
            override fun onPlayerError(error: androidx.media3.common.PlaybackException) {
                onError("Couldn't play")
            }
        }
        player.addListener(listener)
        onDispose {
            player.removeListener(listener)
            player.release()
        }
    }
    AndroidView(
        factory = { ctx ->
            PlayerView(ctx).apply {
                layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
                useController = true
                setShowNextButton(false)
                setShowPreviousButton(false)
                this.player = player
                contentDescription = "Video player"
            }
        },
        modifier = Modifier.fillMaxSize(),
    )
    LaunchedEffect(player) { player.play() }
}
