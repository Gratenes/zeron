package sh.zeron.android.ui

import android.app.Activity
import android.content.ClipData
import android.content.ContentValues
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.Bitmap
import android.provider.MediaStore
import android.view.TextureView
import android.view.WindowManager
import androidx.annotation.DrawableRes
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsIgnoringVisibility
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withContext
import sh.zeron.android.design.Appearance
import sh.zeron.android.design.GeistMono
import sh.zeron.android.design.ThemeMode
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import sh.zeron.android.design.ZeronTheme
import sh.zeron.android.transcript.ChatImage
import sh.zeron.android.transcript.ImageLoad
import sh.zeron.android.transcript.MediaFormat
import sh.zeron.android.transcript.PlayDisc
import sh.zeron.android.transcript.PlayGlyph
import sh.zeron.android.transcript.VideoPlaying
import sh.zeron.android.transcript.VideoSource
import sh.zeron.android.transcript.copyVideo
import sh.zeron.android.transcript.rememberChatImagePainter
import sh.zeron.android.transcript.videoCacheKey
import sh.zeron.android.transcript.videoPlayer
import uniffi.zeron_core.MediaItem
import uniffi.zeron_core.MediaVideo
import java.io.File
import java.io.IOException
import kotlin.math.abs

/** What the media viewer shows: a chat's images and videos, opened at [start]. */
class MediaGallery(val items: List<MediaItem>, val start: Int) {
    companion object {
        /** The gallery for a tapped [reference]: the transcript's media at that item, or just that image when it isn't listed (one linked in text). */
        fun open(media: List<MediaItem>, reference: String): MediaGallery {
            val at = media.indexOfFirst { it.reference == reference }
            return if (at >= 0) MediaGallery(media, at) else MediaGallery(listOf(MediaItem(0uL, reference, null)), 0)
        }
    }
}

private val Accent = Color(0xFF8B7CF6)
private val Glass = Color.White.copy(alpha = 0.14f)
private const val HIDE_AFTER_MS = 3000L

/** Whether the controls show, and what keeps them up: they hide on their own only while a video plays. */
private class Chrome {
    var visible by mutableStateOf(true)
    var playing by mutableStateOf(false)
    var touched by mutableLongStateOf(0L)
    var holds by mutableIntStateOf(0)

    fun poke() {
        visible = true
        touched++
    }

    fun toggle() = if (visible) visible = false else poke()
}

/**
 * Fork (media viewer): a chat's images and videos, fullscreen. Swipe sideways between them and
 * down to close. Videos stream from the chat's computer through [video]; without one, a video
 * shows as its poster.
 */
@Composable
fun MediaViewer(gallery: MediaGallery, load: suspend (String, Boolean) -> ImageLoad, video: VideoSource?, onDismiss: () -> Unit) {
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        ZeronTheme(Appearance(ThemeMode.Dark)) { Viewer(gallery, load, video, onDismiss) }
    }
}

@Composable
private fun Viewer(gallery: MediaGallery, load: suspend (String, Boolean) -> ImageLoad, video: VideoSource?, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val view = LocalView.current
    val window = (view.parent as? DialogWindowProvider)?.window
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val items = gallery.items
    val pager = rememberPagerState(gallery.start) { items.size }
    val chrome = remember { Chrome() }
    var zoomed by remember { mutableStateOf(false) }
    var muted by rememberSaveable { mutableStateOf(false) }
    var speed by rememberSaveable { mutableFloatStateOf(1f) }
    val resume = remember { HashMap<String, Long>() }
    var notice by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val drag = remember { Animatable(0f) }
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val activity = remember(context) { context.findActivity() }
    val current = items[pager.currentPage]
    val strip = !landscape && items.size > 1

    DisposableEffect(activity) {
        val before = activity?.requestedOrientation ?: ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        onDispose { activity?.requestedOrientation = before }
    }
    LaunchedEffect(window) {
        window?.attributes = window?.attributes?.apply { layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES }
    }
    // Immersive: the system bars come and go with the controls, and stay hidden in landscape.
    LaunchedEffect(chrome.visible, landscape, window) {
        val w = window ?: return@LaunchedEffect
        WindowCompat.getInsetsController(w, view).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
            if (chrome.visible && !landscape) show(WindowInsetsCompat.Type.systemBars()) else hide(WindowInsetsCompat.Type.systemBars())
        }
    }
    LaunchedEffect(chrome.visible, chrome.playing, chrome.touched, chrome.holds) {
        if (chrome.visible && chrome.playing && chrome.holds == 0) {
            delay(HIDE_AFTER_MS)
            chrome.visible = false
        }
    }
    LaunchedEffect(pager.currentPage) { chrome.playing = false }
    LaunchedEffect(notice) {
        if (notice != null && !busy) {
            delay(2500)
            notice = null
        }
    }

    val dismissAt = with(density) { 120.dp.toPx() }
    val onDrag: (Float) -> Unit = { dy -> scope.launch { drag.snapTo(drag.value + dy) } }
    val onDragEnd: () -> Unit = { if (abs(drag.value) > dismissAt) onDismiss() else scope.launch { drag.animateTo(0f) } }
    val fade = (1f - abs(drag.value) / 900f).coerceIn(0.3f, 1f)

    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = fade)).testTag("media-viewer")) {
        HorizontalPager(
            state = pager,
            modifier = Modifier.fillMaxSize(),
            userScrollEnabled = !zoomed && items.size > 1,
            beyondViewportPageCount = 1,
        ) { page ->
            val item = items[page]
            val v = item.video
            Box(Modifier.fillMaxSize().graphicsLayer { translationY = drag.value }) {
                if (v != null && video != null) {
                    VideoPage(
                        item, v, video, active = page == pager.settledPage, load = load, chrome = chrome,
                        muted = muted, onMute = { muted = !muted }, speed = speed, onSpeed = { speed = it },
                        landscape = landscape, stripPad = if (strip) 68.dp else 0.dp, resume = resume,
                        onRotate = {
                            activity?.requestedOrientation =
                                if (landscape) ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT else ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                        },
                        onDrag = onDrag, onDragEnd = onDragEnd,
                    )
                } else {
                    ImagePage(item.reference, load, onZoom = { zoomed = it }, onTap = chrome::toggle, onDrag = onDrag, onDragEnd = onDragEnd)
                }
            }
        }

        AnimatedVisibility(chrome.visible, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.align(Alignment.TopCenter)) {
            TopBar(
                name = MediaFormat.name(current.video?.path ?: current.reference),
                counter = MediaFormat.counter(pager.currentPage, items.size),
                busy = busy,
                onClose = onDismiss,
                onShare = {
                    scope.launch {
                        busy = true
                        notice = export(context, current, load, video, save = false) { notice = it }
                        busy = false
                    }
                },
                onSave = {
                    scope.launch {
                        busy = true
                        notice = export(context, current, load, video, save = true) { notice = it }
                        busy = false
                    }
                },
            )
        }
        if (strip) {
            AnimatedVisibility(chrome.visible, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.align(Alignment.BottomCenter)) {
                Filmstrip(items, pager.currentPage, load, Modifier.windowInsetsPadding(barInsets()).padding(bottom = 8.dp)) { i ->
                    chrome.poke()
                    scope.launch { pager.animateScrollToPage(i) }
                }
            }
        }
        notice?.let {
            Text(
                it,
                color = Color.White,
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .windowInsetsPadding(barInsets())
                    .padding(top = 68.dp)
                    .clip(RoundedCornerShape(50))
                    .background(Color(0xE61F1D26))
                    .padding(horizontal = 16.dp, vertical = 9.dp),
            )
        }
    }
}

@kotlin.OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun barInsets() = WindowInsets.systemBarsIgnoringVisibility.union(WindowInsets.displayCutout)

@Composable
private fun TopBar(name: String, counter: String?, busy: Boolean, onClose: () -> Unit, onShare: () -> Unit, onSave: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.6f), Color.Transparent)))
            .windowInsetsPadding(barInsets())
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        GlassButton(ZIcons.Close, "Close", onClose)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
            Text(name, color = Color.White, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            counter?.let { Text(it, color = Color.White.copy(alpha = 0.65f), style = MaterialTheme.typography.labelMedium) }
        }
        GlassButton(ZIcons.Share, "Share", onShare, enabled = !busy)
        Spacer(Modifier.width(8.dp))
        GlassButton(ZIcons.Save, "Save to this phone", onSave, enabled = !busy)
    }
}

@Composable
private fun GlassButton(@DrawableRes icon: Int, description: String, onClick: () -> Unit, enabled: Boolean = true, size: Dp = 44.dp) {
    TonalCircleButton(
        icon, description, onClick = { if (enabled) onClick() },
        modifier = Modifier.alpha(if (enabled) 1f else 0.4f), size = size,
        container = Glass, content = Color.White,
    )
}

@OptIn(UnstableApi::class)
@Composable
private fun VideoPage(
    item: MediaItem,
    v: MediaVideo,
    source: VideoSource,
    active: Boolean,
    load: suspend (String, Boolean) -> ImageLoad,
    chrome: Chrome,
    muted: Boolean,
    onMute: () -> Unit,
    speed: Float,
    onSpeed: (Float) -> Unit,
    landscape: Boolean,
    stripPad: Dp,
    resume: MutableMap<String, Long>,
    onRotate: () -> Unit,
    onDrag: (Float) -> Unit,
    onDragEnd: () -> Unit,
) {
    val poster by produceState<ChatImage?>(null, item.reference) {
        value = (load(item.reference, false) as? ImageLoad.Ready)?.image
    }
    Box(Modifier.fillMaxSize()) {
        if (!active) {
            poster?.let { Image(rememberChatImagePainter(it, maxSide = 1600), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
            PlayDisc(76.dp, modifier = Modifier.align(Alignment.Center))
        } else {
            Player(v, source, poster, chrome, muted, onMute, speed, onSpeed, landscape, stripPad, resume, onRotate, onDrag, onDragEnd)
        }
    }
}

private class SeekFlash(val back: Boolean, val total: Long, val id: Int)

@OptIn(UnstableApi::class)
@Composable
private fun Player(
    v: MediaVideo,
    source: VideoSource,
    poster: ChatImage?,
    chrome: Chrome,
    muted: Boolean,
    onMute: () -> Unit,
    speed: Float,
    onSpeed: (Float) -> Unit,
    landscape: Boolean,
    stripPad: Dp,
    resume: MutableMap<String, Long>,
    onRotate: () -> Unit,
    onDrag: (Float) -> Unit,
    onDragEnd: () -> Unit,
) {
    val context = LocalContext.current
    val bytes = v.bytes.toLong()
    val key = videoCacheKey(source, v.path, bytes)
    val player = remember(key) {
        videoPlayer(context, source, v.path, v.mimeType, bytes).apply {
            resume[key]?.let { seekTo(it) }
            playWhenReady = true
        }
    }
    var firstFrame by remember(key) { mutableStateOf(false) }
    var problem by remember(key) { mutableStateOf<String?>(null) }
    var state by remember(key) { mutableIntStateOf(Player.STATE_BUFFERING) }
    var playing by remember(key) { mutableStateOf(false) }
    var wanted by remember(key) { mutableStateOf(true) }
    var position by remember(key) { mutableLongStateOf(resume[key] ?: 0L) }
    var buffered by remember(key) { mutableLongStateOf(0L) }
    var duration by remember(key) { mutableStateOf(v.durationMs?.toLong()) }
    var scrub by remember(key) { mutableStateOf<Long?>(null) }
    var flash by remember(key) { mutableStateOf<SeekFlash?>(null) }
    var aspect by remember(key) { mutableFloatStateOf(v.aspect) }

    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                problem = MediaFormat.playbackProblem(error.errorCode, v.mimeType)
                chrome.visible = true
            }
            override fun onVideoSizeChanged(videoSize: VideoSize) {
                if (videoSize.width > 0 && videoSize.height > 0) aspect = videoSize.width * videoSize.pixelWidthHeightRatio / videoSize.height
            }
            override fun onRenderedFirstFrame() {
                firstFrame = true
            }
            override fun onPlaybackStateChanged(playbackState: Int) {
                state = playbackState
                if (playbackState == Player.STATE_ENDED) chrome.visible = true
            }
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                playing = isPlaying
                chrome.playing = isPlaying
            }
            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                wanted = playWhenReady
            }
        }
        player.addListener(listener)
        VideoPlaying.key = key
        onDispose {
            resume[key] = if (player.playbackState == Player.STATE_ENDED) 0L else player.currentPosition
            if (VideoPlaying.key == key) VideoPlaying.key = null
            chrome.playing = false
            player.removeListener(listener)
            player.release()
        }
    }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle, player) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_PAUSE) player.pause() }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    LaunchedEffect(player, muted) { player.volume = if (muted) 0f else 1f }
    LaunchedEffect(player, speed) { player.setPlaybackSpeed(speed) }
    LaunchedEffect(player) {
        while (true) {
            position = player.currentPosition
            buffered = player.bufferedPosition
            player.duration.takeIf { it != C.TIME_UNSET && it > 0 }?.let { duration = it }
            delay(200)
        }
    }
    LaunchedEffect(flash?.id) {
        if (flash != null) {
            delay(700)
            flash = null
        }
    }

    fun seekBy(delta: Long) {
        player.seekTo(MediaFormat.seek(player.currentPosition, delta, duration))
        position = player.currentPosition
        chrome.poke()
    }
    fun playPause() {
        when {
            player.playbackState == Player.STATE_ENDED -> { player.seekTo(0); player.play() }
            player.playWhenReady -> player.pause()
            else -> player.play()
        }
        chrome.poke()
    }

    Box(Modifier.fillMaxSize()) {
        // A TextureView, not a SurfaceView: it draws inside the dialog's window like any view,
        // so it fits its box and follows the swipe-down.
        AndroidView(
            factory = { ctx ->
                TextureView(ctx).apply {
                    keepScreenOn = true
                    player.setVideoTextureView(this)
                }
            },
            modifier = Modifier.fillMaxSize().wrapContentSize(Alignment.Center).aspectRatio(aspect),
        )
        if (!firstFrame) {
            poster?.let { Image(rememberChatImagePainter(it, maxSide = 1600), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
        }
        // Taps: one shows or hides the controls, two on either half skip 10 s back or ahead.
        Box(
            Modifier
                .fillMaxSize()
                .pointerInput(player) {
                    detectTapGestures(
                        onTap = { chrome.toggle() },
                        onDoubleTap = { at ->
                            val back = at.x < size.width / 2
                            val delta = if (back) -MediaFormat.SKIP_MS else MediaFormat.SKIP_MS
                            player.seekTo(MediaFormat.seek(player.currentPosition, delta, duration))
                            val last = flash
                            flash = SeekFlash(back, if (last != null && last.back == back) last.total + delta else delta, (last?.id ?: 0) + 1)
                        },
                    )
                }
                .pointerInput(Unit) {
                    detectVerticalDragGestures(onDragEnd = onDragEnd, onDragCancel = onDragEnd) { change, dy ->
                        change.consume()
                        onDrag(dy)
                    }
                },
        )
        flash?.let { SeekRipple(it, Modifier.align(if (it.back) Alignment.CenterStart else Alignment.CenterEnd)) }

        val buffering = state == Player.STATE_BUFFERING && problem == null
        if (buffering && !chrome.visible) {
            CircularProgressIndicator(Modifier.align(Alignment.Center).size(56.dp), color = Color.White, strokeWidth = 3.dp)
        }
        problem?.let { text ->
            Column(
                Modifier.align(Alignment.Center).padding(32.dp).clip(RoundedCornerShape(24.dp)).background(Color(0xE61F1D26)).padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                ZIcon(ZIcons.Warning, null, Modifier.size(28.dp), tint = Color(0xFFFFB4A9))
                Text("Couldn't play this video", color = Color.White, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 10.dp))
                Text(text, color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 6.dp))
                FilledTonalButton(onClick = { problem = null; player.prepare(); player.play() }, modifier = Modifier.padding(top = 16.dp)) { Text("Try again") }
            }
        }
        AnimatedVisibility(chrome.visible && problem == null, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.align(Alignment.Center)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(if (landscape) 56.dp else 36.dp)) {
                SkipButton(back = true) { seekBy(-MediaFormat.SKIP_MS) }
                CenterPlay(wanted && state != Player.STATE_ENDED, ended = state == Player.STATE_ENDED, buffering = buffering && wanted, onClick = ::playPause)
                SkipButton(back = false) { seekBy(MediaFormat.SKIP_MS) }
            }
        }
        AnimatedVisibility(chrome.visible, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.align(Alignment.BottomCenter)) {
            val shown = scrub ?: position
            val scrubber: @Composable (Modifier) -> Unit = { m ->
                Scrubber(
                    shown, buffered, duration, m,
                    onScrub = { at ->
                        if (at != null && scrub == null) chrome.holds++
                        if (at == null && scrub != null) chrome.holds--
                        scrub = at
                    },
                    onSeek = { at ->
                        player.seekTo(at)
                        position = at
                        chrome.poke()
                    },
                )
            }
            val time = MediaFormat.position(shown, duration)
            val total = duration?.let(MediaFormat::duration) ?: "--:--"
            Column(
                Modifier
                    .fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.7f))))
                    .windowInsetsPadding(barInsets())
                    .padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 8.dp + stripPad),
            ) {
                if (landscape) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        TimeLabel(time)
                        scrubber(Modifier.weight(1f))
                        TimeLabel(total)
                        SpeedPill(speed, chrome, onSpeed)
                        GlassButton(if (muted) ZIcons.VolumeOff else ZIcons.VolumeOn, if (muted) "Unmute" else "Mute", onMute, size = 40.dp)
                        GlassButton(ZIcons.Rotate, "Portrait", onRotate, size = 40.dp)
                    }
                } else {
                    Row(Modifier.fillMaxWidth()) {
                        TimeLabel(time)
                        Spacer(Modifier.weight(1f))
                        TimeLabel(total)
                    }
                    scrubber(Modifier.fillMaxWidth())
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        SpeedPill(speed, chrome, onSpeed)
                        Spacer(Modifier.weight(1f))
                        GlassButton(if (muted) ZIcons.VolumeOff else ZIcons.VolumeOn, if (muted) "Unmute" else "Mute", onMute, size = 40.dp)
                        Spacer(Modifier.width(8.dp))
                        GlassButton(ZIcons.Rotate, "Landscape", onRotate, size = 40.dp)
                    }
                }
            }
        }
    }
}

@Composable
private fun TimeLabel(text: String) {
    Text(text, color = Color.White, fontFamily = GeistMono, fontSize = 12.sp, fontWeight = FontWeight.Medium)
}

@Composable
private fun CenterPlay(playing: Boolean, ended: Boolean, buffering: Boolean, onClick: () -> Unit) {
    Box(Modifier.size(84.dp), contentAlignment = Alignment.Center) {
        Box(
            Modifier
                .size(76.dp)
                .clip(CircleShape)
                .background(Color.White)
                .clickable(onClickLabel = if (playing) "Pause" else "Play", onClick = onClick)
                .semantics { contentDescription = if (ended) "Play again" else if (playing) "Pause" else "Play" },
            contentAlignment = Alignment.Center,
        ) {
            if (ended) ZIcon(ZIcons.Restart, null, Modifier.size(32.dp), tint = Color(0xFF15131C))
            else PlayGlyph(playing, Color(0xFF15131C), Modifier.size(26.dp))
        }
        if (buffering) CircularProgressIndicator(Modifier.fillMaxSize(), color = Accent, strokeWidth = 3.dp)
    }
}

@Composable
private fun SkipButton(back: Boolean, onClick: () -> Unit) {
    Box(
        Modifier
            .size(56.dp)
            .clip(CircleShape)
            .background(Glass)
            .clickable(onClickLabel = if (back) "Back 10 seconds" else "Ahead 10 seconds", onClick = onClick)
            .semantics { contentDescription = if (back) "Back 10 seconds" else "Ahead 10 seconds" },
        contentAlignment = Alignment.Center,
    ) {
        ZIcon(if (back) ZIcons.SeekBack else ZIcons.SeekForward, null, Modifier.size(34.dp), tint = Color.White)
        Text("10", color = Color.White, fontSize = 10.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 1.dp))
    }
}

@Composable
private fun SeekRipple(flash: SeekFlash, modifier: Modifier) {
    val half = RoundedCornerShape(
        topStartPercent = if (flash.back) 0 else 50, bottomStartPercent = if (flash.back) 0 else 50,
        topEndPercent = if (flash.back) 50 else 0, bottomEndPercent = if (flash.back) 50 else 0,
    )
    Box(
        modifier.fillMaxHeight(0.7f).fillMaxWidth(0.38f).clip(half).background(Color.White.copy(alpha = 0.12f)),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            ZIcon(if (flash.back) ZIcons.SeekBack else ZIcons.SeekForward, null, Modifier.size(30.dp), tint = Color.White)
            Text(MediaFormat.skipLabel(flash.total), color = Color.White, style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(top = 6.dp))
        }
    }
}

/** The playhead track: played in the accent, buffered in soft white; drag or tap to seek. */
@Composable
private fun Scrubber(position: Long, buffered: Long, duration: Long?, modifier: Modifier, onScrub: (Long?) -> Unit, onSeek: (Long) -> Unit) {
    val total = duration ?: 0L
    var dragging by remember { mutableStateOf(false) }
    Canvas(
        modifier
            .height(32.dp)
            .semantics { contentDescription = "Seek bar" }
            .pointerInput(total) {
                if (total <= 0) return@pointerInput
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    dragging = true
                    var at = MediaFormat.scrub(down.position.x, size.width.toFloat(), total)
                    onScrub(at)
                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.firstOrNull { it.id == down.id } ?: break
                        if (!change.pressed) break
                        change.consume()
                        at = MediaFormat.scrub(change.position.x, size.width.toFloat(), total)
                        onScrub(at)
                    }
                    dragging = false
                    onScrub(null)
                    onSeek(at)
                }
            },
    ) {
        val y = size.height / 2
        val h = (if (dragging) 6.dp else 4.dp).toPx()
        val r = CornerRadius(h / 2)
        fun x(ms: Long) = if (total > 0) size.width * (ms.toFloat() / total).coerceIn(0f, 1f) else 0f
        drawRoundRect(Color.White.copy(alpha = 0.22f), Offset(0f, y - h / 2), Size(size.width, h), r)
        drawRoundRect(Color.White.copy(alpha = 0.45f), Offset(0f, y - h / 2), Size(x(buffered), h), r)
        drawRoundRect(Accent, Offset(0f, y - h / 2), Size(x(position), h), r)
        if (dragging) drawCircle(Accent.copy(alpha = 0.3f), 14.dp.toPx(), Offset(x(position), y))
        drawCircle(Color.White, (if (dragging) 8.dp else 7.dp).toPx(), Offset(x(position), y))
    }
}

@Composable
private fun SpeedPill(speed: Float, chrome: Chrome, onSpeed: (Float) -> Unit) {
    var open by remember { mutableStateOf(false) }
    DisposableEffect(open) {
        if (open) chrome.holds++
        onDispose { if (open) chrome.holds-- }
    }
    Box {
        Text(
            MediaFormat.speedChip(speed),
            color = Color.White,
            fontFamily = GeistMono,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier
                .clip(RoundedCornerShape(50))
                .background(if (speed != 1f) Accent.copy(alpha = 0.35f) else Glass)
                .clickable(onClickLabel = "Playback speed") { open = true }
                .padding(horizontal = 14.dp, vertical = 9.dp),
        )
        DropdownMenu(open, onDismissRequest = { open = false }, shape = RoundedCornerShape(18.dp), containerColor = Color(0xFF1F1D26)) {
            Text(
                "Playback speed",
                color = Color.White.copy(alpha = 0.6f),
                style = MaterialTheme.typography.labelMedium,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
            MediaFormat.SPEEDS.forEach { s ->
                DropdownMenuItem(
                    text = { Text(MediaFormat.speedLabel(s), color = Color.White) },
                    onClick = {
                        onSpeed(s)
                        open = false
                        chrome.poke()
                    },
                    trailingIcon = if (s == speed) ({ ZIcon(ZIcons.Check, "Selected", Modifier.size(18.dp), tint = Accent) }) else null,
                )
            }
        }
    }
}

@Composable
private fun ImagePage(
    reference: String,
    load: suspend (String, Boolean) -> ImageLoad,
    onZoom: (Boolean) -> Unit,
    onTap: () -> Unit,
    onDrag: (Float) -> Unit,
    onDragEnd: () -> Unit,
) {
    val result by produceState<ImageLoad?>(null, reference) { value = load(reference, true) }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        when (val r = result) {
            null -> CircularProgressIndicator(Modifier.size(40.dp), color = Color.White, strokeWidth = 3.dp)
            is ImageLoad.Ready -> ZoomableImage(r.image, onZoom, onTap, onDrag, onDragEnd)
            else -> Text("Couldn't load this image", color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable
private fun ZoomableImage(image: ChatImage, onZoom: (Boolean) -> Unit, onTap: () -> Unit, onDrag: (Float) -> Unit, onDragEnd: () -> Unit) {
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    DisposableEffect(Unit) { onDispose { onZoom(false) } }
    Image(
        rememberChatImagePainter(image),
        contentDescription = "Image",
        contentScale = ContentScale.Fit,
        modifier = Modifier
            .fillMaxSize()
            .pointerInput(Unit) {
                detectTapGestures(
                    onTap = { onTap() },
                    onDoubleTap = { at ->
                        if (scale > 1f) {
                            scale = 1f
                            offset = Offset.Zero
                        } else {
                            scale = 2.5f
                            offset = (Offset(size.width / 2f, size.height / 2f) - at) * 1.5f
                        }
                        onZoom(scale > 1f)
                    },
                )
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    var dismissing = false
                    do {
                        val event = awaitPointerEvent()
                        val zoom = event.calculateZoom()
                        val pan = event.calculatePan()
                        if (event.changes.size > 1 || scale > 1f) {
                            scale = (scale * zoom).coerceIn(1f, 5f)
                            val maxX = size.width * (scale - 1f) / 2f
                            val maxY = size.height * (scale - 1f) / 2f
                            offset = Offset((offset.x + pan.x * scale).coerceIn(-maxX, maxX), (offset.y + pan.y * scale).coerceIn(-maxY, maxY))
                            if (scale == 1f) offset = Offset.Zero
                            onZoom(scale > 1f)
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                        } else if (dismissing || abs(pan.y) > abs(pan.x) * 1.5f) {
                            dismissing = true
                            onDrag(pan.y)
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                        }
                    } while (event.changes.any { it.pressed })
                    if (dismissing) onDragEnd()
                }
            }
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
                translationX = offset.x
                translationY = offset.y
            },
    )
}

@Composable
private fun Filmstrip(items: List<MediaItem>, current: Int, load: suspend (String, Boolean) -> ImageLoad, modifier: Modifier, onPick: (Int) -> Unit) {
    val list = rememberLazyListState()
    LaunchedEffect(current) { list.animateScrollToItem(maxOf(0, current - 2)) }
    LazyRow(
        state = list,
        modifier = modifier.fillMaxWidth().height(52.dp),
        contentPadding = PaddingValues(horizontal = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        itemsIndexed(items) { i, item -> Thumb(item, i == current, load) { onPick(i) } }
    }
}

@Composable
private fun Thumb(item: MediaItem, selected: Boolean, load: suspend (String, Boolean) -> ImageLoad, onClick: () -> Unit) {
    val image by produceState<ChatImage?>(null, item.reference) {
        value = (load(item.reference, false) as? ImageLoad.Ready)?.image
    }
    val shape = RoundedCornerShape(10.dp)
    Box(
        Modifier
            .size(48.dp)
            .clip(shape)
            .background(Color.White.copy(alpha = 0.1f))
            .then(if (selected) Modifier.border(2.dp, Accent, shape) else Modifier.alpha(0.55f))
            .clickable(onClickLabel = if (item.video != null) "Show video" else "Show image", onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        image?.let { Image(rememberChatImagePainter(it, maxSide = 256), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
        if (item.video != null) {
            Box(Modifier.size(20.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.55f)), contentAlignment = Alignment.Center) {
                PlayGlyph(false, Color.White, Modifier.size(8.dp))
            }
        }
    }
}

private fun Context.findActivity(): Activity? {
    var c: Context? = this
    while (c is ContextWrapper) {
        if (c is Activity) return c
        c = c.baseContext
    }
    return null
}

/**
 * Shares the item, or saves it to the phone's Movies/Zeron or Pictures/Zeron. A video is read in
 * full first, from the cache and then over the relay, with its progress in [progress]. Returns
 * what to tell the reader.
 */
private suspend fun export(
    context: Context,
    item: MediaItem,
    load: suspend (String, Boolean) -> ImageLoad,
    source: VideoSource?,
    save: Boolean,
    progress: (String) -> Unit,
): String? {
    val v = item.video
    return try {
        if (v != null && source != null) {
            val bytes = v.bytes.toLong()
            val name = MediaFormat.name(v.path)
            var shown = -1
            val onProgress: (Float) -> Unit = { f ->
                val pct = (f * 100).toInt()
                if (pct != shown) {
                    shown = pct
                    progress((if (save) "Saving video · " else "Getting video ready · ") + "$pct%")
                }
            }
            progress(if (save) "Saving video…" else "Getting video ready…")
            if (save) {
                saveToMediaStore(context, name, v.mimeType, video = true) { out -> copyVideo(context, source, v.path, bytes, out, onProgress) }
                "Saved to Movies/Zeron"
            } else {
                val file = sharedFile(context, name)
                runInterruptible(Dispatchers.IO) { file.outputStream().use { copyVideo(context, source, v.path, bytes, it, onProgress) } }
                shareFile(context, file, v.mimeType)
                null
            }
        } else {
            val image = (load(item.reference, true) as? ImageLoad.Ready)?.image ?: return "Couldn't load this image"
            val ext = image.mimeType.substringAfter('/')
            val name = MediaFormat.name(item.reference).substringBeforeLast('.').ifEmpty { "image" } + ".$ext"
            val write: (java.io.OutputStream) -> Unit = { out ->
                val animation = image.animation
                if (animation != null) out.write(animation) else image.still.asAndroidBitmap().compress(Bitmap.CompressFormat.PNG, 100, out)
            }
            if (save) {
                saveToMediaStore(context, name, image.mimeType, video = false, write)
                "Saved to Pictures/Zeron"
            } else {
                val file = sharedFile(context, name)
                withContext(Dispatchers.IO) { file.outputStream().use(write) }
                shareFile(context, file, image.mimeType)
                null
            }
        }
    } catch (e: IOException) {
        if (save) "Couldn't save it: ${e.message ?: "the computer didn't answer"}" else "Couldn't share it: ${e.message ?: "the computer didn't answer"}"
    }
}

private fun sharedFile(context: Context, name: String): File {
    val dir = File(context.cacheDir, "shared").apply { mkdirs() }
    return File(dir, name.replace('/', '_'))
}

private fun shareFile(context: Context, file: File, mimeType: String) {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val send = Intent(Intent.ACTION_SEND)
        .setType(mimeType)
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newRawUri(null, uri)
    context.startActivity(Intent.createChooser(send, null))
}

private suspend fun saveToMediaStore(context: Context, name: String, mimeType: String, video: Boolean, write: (java.io.OutputStream) -> Unit) {
    val resolver = context.contentResolver
    val collection = if (video) {
        MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    } else {
        MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    }
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, name)
        put(MediaStore.MediaColumns.MIME_TYPE, mimeType)
        put(MediaStore.MediaColumns.RELATIVE_PATH, if (video) "Movies/Zeron" else "Pictures/Zeron")
        put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val uri = withContext(Dispatchers.IO) { resolver.insert(collection, values) } ?: throw IOException("the phone's storage refused it")
    try {
        runInterruptible(Dispatchers.IO) {
            resolver.openOutputStream(uri)?.use(write) ?: throw IOException("the phone's storage refused it")
        }
        withContext(Dispatchers.IO) {
            resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        }
    } catch (e: Throwable) {
        withContext(Dispatchers.IO + kotlinx.coroutines.NonCancellable) { resolver.delete(uri, null, null) }
        throw e
    }
}
