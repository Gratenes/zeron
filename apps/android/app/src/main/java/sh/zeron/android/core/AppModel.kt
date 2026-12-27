package sh.zeron.android.core

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import kotlinx.coroutines.CompletableDeferred
import sh.zeron.android.BuildConfig
import sh.zeron.android.design.Appearance
import sh.zeron.android.design.ThemeMode
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.zeron_core.ConnectivityState
import uniffi.zeron_core.ProjectView
import uniffi.zeron_core.SendState
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.zeron_core.AuthCallback
import uniffi.zeron_core.AuthOrg
import uniffi.zeron_core.ChatConfig
import uniffi.zeron_core.ClientEvent
import uniffi.zeron_core.ClientListener
import uniffi.zeron_core.Connectivity
import uniffi.zeron_core.CoreClient
import uniffi.zeron_core.CoreConfig
import uniffi.zeron_core.Credentials
import uniffi.zeron_core.DemoFixture
import uniffi.zeron_core.DemoOptions
import uniffi.zeron_core.NewSession
import uniffi.zeron_core.SandboxLevel
import uniffi.zeron_core.SendRequest
import uniffi.zeron_core.BusyPolicy
import uniffi.zeron_core.SessionRow
import uniffi.zeron_core.SessionTarget
import uniffi.zeron_core.StreamSpeed
import uniffi.zeron_core.TranscriptScale
import uniffi.zeron_core.WorkspaceSnapshot
import uniffi.zeron_core.WorktreeSpec
import uniffi.zeron_core.authExchangeCode
import uniffi.zeron_core.authListOrgs
import uniffi.zeron_core.authProductionEdgeUrl
import uniffi.zeron_core.authRefresh
import uniffi.zeron_core.parseAuthCallback
import uniffi.zeron_core.workosAuthorizeUrl
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors

data class LaunchOptions(
    val demo: Boolean = false,
    val fast: Boolean = false,
    val longReply: Boolean = false,
    val big: Boolean = false,
    val huge: Boolean = false,
    val noProjects: Boolean = false,
    val signedOut: Boolean = false,
    val route: String? = null,
    val companion: String? = null,
    val terminalDemo: Boolean = false,
    val cloud: Boolean = false,
    val wallpaper: String? = null,
    val wallpaperEffect: String? = null,
    val voicePreview: Boolean = false,
    val voiceStage: Boolean = false,
    val remoteVoice: Boolean = false,
    val voiceSelfTest: Boolean = false,
    val dev: Pair<String, String>? = null,
    val edge: String? = null,
    val noRelayLayer: Boolean = false,
    val sendOnOpen: String? = null,
    /** `--ez phone-host true`: switch agent phone access on (all groups) for rigs (debuggable builds). */
    val phoneHost: Boolean = false,
)

class AppModel(private val app: Application) {
    private val scope = MainScope()
    private val main = Handler(Looper.getMainLooper())
    val credentials = CredentialStore(app)
    val wallpaper = WallpaperStore(app)

    val voice: sh.zeron.android.voice.VoiceController by lazy {
        sh.zeron.android.voice.VoiceController(app, client, workspace)
    }

    /** Agents as Android Auto sees them (watching only while a car is connected). */
    val car: sh.zeron.android.car.CarAgents by lazy { sh.zeron.android.car.CarAgents(app, this) }

    private val _client = MutableStateFlow<CoreClient?>(null)
    val client: StateFlow<CoreClient?> = _client.asStateFlow()

    private val _workspace = MutableStateFlow<WorkspaceSnapshot?>(null)
    val workspace: StateFlow<WorkspaceSnapshot?> = _workspace.asStateFlow()

    /** The core's snapshot before [heldDeletes] are taken out of it. */
    private var rawWorkspace: WorkspaceSnapshot? = null

    /** Deletes waiting out their Undo, with the timer that sends them. Their rows are hidden meanwhile. */
    private val heldDeletes = LinkedHashMap<String, kotlinx.coroutines.Job>()

    private val _connectivity = MutableStateFlow<Connectivity?>(null)
    val connectivity: StateFlow<Connectivity?> = _connectivity.asStateFlow()

    private val _sessionEvents = MutableSharedFlow<String>(extraBufferCapacity = 256)
    val sessionEvents: SharedFlow<String> = _sessionEvents

    val orgChoice = MutableStateFlow<Pair<List<AuthOrg>, CompletableDeferred<AuthOrg?>>?>(null)
    val signInError = MutableStateFlow<String?>(null)

    val toasts = MutableSharedFlow<Toast>(extraBufferCapacity = 8)

    fun toast(message: String, action: String? = null, run: (() -> Unit)? = null) {
        toasts.tryEmit(Toast(message, action, run))
    }

    private val settings = app.getSharedPreferences("settings", 0).also(UiPrefs::load)
    private val _appearance = MutableStateFlow(
        Appearance(
            runCatching { ThemeMode.valueOf(settings.getString("theme", "System")!!) }.getOrDefault(ThemeMode.System),
            settings.getBoolean("dynamicColor", false),
        ),
    )
    val appearance: StateFlow<Appearance> = _appearance.asStateFlow()

    fun setAppearance(value: Appearance) {
        _appearance.value = value
        settings.edit().putString("theme", value.mode.name).putBoolean("dynamicColor", value.dynamicColor).apply()
    }

    /** Android Auto: pause the music while Zeron speaks (louder than ducking in cars with a quiet navigation voice). */
    private val _carPausesMusic = MutableStateFlow(settings.getBoolean("car.pausesMusic", false))
    val carPausesMusic: StateFlow<Boolean> = _carPausesMusic.asStateFlow()

    fun setCarPausesMusic(on: Boolean) {
        _carPausesMusic.value = on
        settings.edit().putBoolean("car.pausesMusic", on).apply()
    }

    /** Android Auto dictation: on-device Parakeet (downloaded once) or the phone's Android recognizer. */
    val localDictation: sh.zeron.android.car.LocalAsr by lazy {
        sh.zeron.android.car.LocalAsr(app, sh.zeron.android.car.LocalModel(java.io.File(app.filesDir, "models/parakeet-unified-en-int8")))
    }
    private val _carDictationEngine = MutableStateFlow(
        runCatching { sh.zeron.android.car.DictationEngine.valueOf(settings.getString("car.dictation", null)!!) }
            .getOrDefault(sh.zeron.android.car.DictationEngine.Android),
    )
    val carDictationEngine: StateFlow<sh.zeron.android.car.DictationEngine> = _carDictationEngine.asStateFlow()
    private var modelDownload: Job? = null

    /** Choosing Local starts the model download if it isn't on the phone (the Android recognizer answers until it is). */
    fun setCarDictationEngine(engine: sh.zeron.android.car.DictationEngine) {
        _carDictationEngine.value = engine
        settings.edit().putString("car.dictation", engine.name).apply()
        if (engine == sh.zeron.android.car.DictationEngine.Local) downloadDictationModel() else localDictation.release()
    }

    fun downloadDictationModel() {
        if (modelDownload?.isActive == true) return
        val model = localDictation.model
        model.reset()
        if (model.isReady()) return
        modelDownload = scope.launch { runCatching { model.download() } }
    }

    fun removeDictationModel() {
        modelDownload?.cancel()
        localDictation.release()
        localDictation.model.remove()
        if (_carDictationEngine.value == sh.zeron.android.car.DictationEngine.Local) setCarDictationEngine(sh.zeron.android.car.DictationEngine.Android)
    }

    private val _groupByProject = MutableStateFlow(settings.getBoolean("groupByProject", false))
    val groupByProject: StateFlow<Boolean> = _groupByProject.asStateFlow()

    fun setGroupByProject(on: Boolean) {
        _groupByProject.value = on
        settings.edit().putBoolean("groupByProject", on).apply()
    }

    private val _archiveAfterDays = MutableStateFlow(settings.getInt("archiveAfterDays", 0))
    /** Sessions idle this many days are archived while the app is open (0: never). */
    val archiveAfterDays: StateFlow<Int> = _archiveAfterDays.asStateFlow()

    fun setArchiveAfterDays(days: Int) {
        _archiveAfterDays.value = days
        settings.edit().putInt("archiveAfterDays", days).apply()
        lastIdleSweepMs = 0L
        rawWorkspace?.let(::sweepIdle)
    }

    private var seenArchived: Set<String>? = null
    private var lastIdleSweepMs = 0L

    /** Archives sessions idle past [archiveAfterDays], at most every few minutes, with Undo. */
    private fun sweepIdle(ws: WorkspaceSnapshot) {
        val now = System.currentTimeMillis()
        val rows = sh.zeron.android.ui.frontRows(ws)
        val before = decodeCameBack(settings.getString("archive.cameBack", null))
        val cameBack = noteCameBack(before, seenArchived, rows.mapTo(HashSet()) { it.id }, now)
        if (cameBack != before) settings.edit().putString("archive.cameBack", encodeCameBack(cameBack)).apply()
        seenArchived = ws.archived.mapTo(HashSet()) { it.id }
        val days = _archiveAfterDays.value
        if (days <= 0 || !inForeground || now - lastIdleSweepMs < IDLE_SWEEP_EVERY_MS) return
        lastIdleSweepMs = now
        val ids = idleSessions(rows, days, now, cameBack)
        if (ids.isEmpty()) return
        ids.forEach { id -> attempt("archive") { _client.value?.archiveSession(id) } }
        toast(if (ids.size == 1) "Archived 1 idle session" else "Archived ${ids.size} idle sessions", "Undo") { ids.forEach(::unarchive) }
    }

    private val _collapsed = MutableStateFlow(settings.getStringSet("collapsedGroups", emptySet())!!.toSet())
    val collapsed: StateFlow<Set<String>> = _collapsed.asStateFlow()

    fun setGroupCollapsed(id: String, collapsed: Boolean) {
        _collapsed.value = if (collapsed) _collapsed.value + id else _collapsed.value - id
        settings.edit().putStringSet("collapsedGroups", _collapsed.value).apply()
    }

    val drafts = Drafts(app)

    private val persistsNewSession get() = !launch.demo
    private var volatileNewSessionText = ""

    var newSessionText: String
        get() = if (persistsNewSession) drafts.load(Drafts.NEW_SESSION) else volatileNewSessionText
        set(value) {
            if (persistsNewSession) drafts.save(Drafts.NEW_SESSION, value) else volatileNewSessionText = value
        }

    var newSessionAttachments: List<sh.zeron.android.ui.StagedAttachment> = emptyList()

    var lastDraft: NewSessionDraft = storedDraft()
        set(value) {
            field = value
            if (persistsNewSession) {
                settings.edit()
                    .putString("draft.project", value.projectId)
                    .putString("draft.host", value.hostId)
                    .putString("draft.harness", value.harness)
                    .putString("draft.model", value.model)
                    .putString("draft.effort", value.effort)
                    .putBoolean("draft.cloud", value.cloud)
                    .putString("draft.access", value.access?.name)
                    .putBoolean("draft.plan", value.plan)
                    .apply()
            }
        }

    private fun storedDraft() = NewSessionDraft(
        projectId = settings.getString("draft.project", null),
        hostId = settings.getString("draft.host", null),
        harness = settings.getString("draft.harness", null) ?: "claude-code",
        model = settings.getString("draft.model", null),
        effort = settings.getString("draft.effort", null),
        cloud = settings.getBoolean("draft.cloud", false),
        access = settings.getString("draft.access", null)?.let { runCatching { uniffi.zeron_core.AccessMode.valueOf(it) }.getOrNull() },
        plan = settings.getBoolean("draft.plan", false),
    )

    var launch = LaunchOptions()
        private set

    val isDemo: Boolean get() = _client.value?.isDemo() == true
    private val snapshots = SnapshotScheduler<CoreClient, WorkspaceSnapshot>(
        background = Executors.newSingleThreadExecutor { Thread(it, "zeron-workspace").apply { isDaemon = true } },
        main = { main.post(it) },
        currentClient = { _client.value },
        published = { rawWorkspace },
        setPublished = {
            rawWorkspace = it
            _workspace.value = it.hiding(heldDeletes.keys)
            sweepIdle(it)
        },
        revisionOf = { it.revision },
        clientRevision = { it.workspaceRevision() },
        build = { it.workspace() },
    )
    private var authState: String?
        get() = settings.getString("authState", null)
        set(value) = settings.edit().putString("authState", value).apply()

    private val listener = object : ClientListener {
        override fun onEvent(event: ClientEvent) {
            main.post { handle(event) }
        }
    }

    fun boot(options: LaunchOptions) {
        launch = rigLaunch(options)
        if (_client.value != null) return
        if (options.signedOut) credentials.clear()
        if (options.demo) lastDraft = NewSessionDraft()
        watchNetwork()
        options.wallpaper?.let { path ->
            if (path == "none") wallpaper.remove() else scope.launch { wallpaper.set(File(path)) }
        }
        options.wallpaperEffect?.let { name ->
            WallpaperStore.effects.firstOrNull { it.name.equals(name, ignoreCase = true) }?.let(wallpaper::setEffect)
        }
        if (options.remoteVoice) voice.forced = true
        if (options.voicePreview && voice.preview() && options.voiceStage) voice.requestStage()
        if (options.voiceSelfTest) voice.selfTest()
        val stored = credentials.stored()
        when {
            options.dev != null -> start(Credentials.Dev(options.dev.first, options.dev.second))
            options.demo || options.route != null && stored == null -> start(Credentials.Demo(demoOptions()))
            stored != null -> start(stored)
        }
        scope.launch {
            while (true) {
                delay(30_000)
                if (inForeground) refreshWorkspace()
            }
        }
    }

    fun demoOptions() = DemoOptions(
        fixture = if (launch.noProjects) DemoFixture.NO_PROJECTS else DemoFixture.STANDARD,
        transcriptScale = when {
            launch.huge -> TranscriptScale.Huge
            launch.big -> TranscriptScale.Big
            else -> TranscriptScale.Normal
        },
        streamSpeed = if (launch.fast) StreamSpeed.FAST else StreamSpeed.REALISTIC,
        longReply = launch.longReply,
    )

    private val coreDir get() = File(app.filesDir, "core")

    private fun claimCoreDir(credentials: Credentials) {
        val owner = when (credentials) {
            is Credentials.WorkOs -> "${credentials.userId}/${credentials.orgId}"
            is Credentials.Dev -> "${credentials.userId}/${credentials.orgId}"
            is Credentials.Demo -> return
        }
        val marker = File(coreDir, ".owner")
        if (runCatching { marker.readText() }.getOrNull() != owner) coreDir.deleteRecursively()
        coreDir.mkdirs()
        marker.writeText(owner)
    }

    private fun start(credentials: Credentials): Boolean {
        val demo = credentials is Credentials.Demo
        val dir = if (demo) File(app.filesDir, "demo") else coreDir
        if (!demo) claimCoreDir(credentials)
        dir.mkdirs()
        val config = CoreConfig(
            edgeUrl = edgeUrl,
            dataDir = dir.path,
            deviceId = deviceId,
            deviceName = deviceName(),
            platform = "android",
            appVersion = app.packageManager.getPackageInfo(app.packageName, 0).versionName ?: "0",
            relayLayer = !launch.noRelayLayer,
        )
        return try {
            val client = CoreClient(config, credentials, listener)
            if (credentials is Credentials.WorkOs) this.credentials.store(credentials)
            _client.value = client
            startPhoneHost()
            client.setNetworkOnline(networkPath.online)
            refreshWorkspace()
            client.preloadSessions()
            cloud.refresh()
            backfillProfile()
            true
        } catch (e: Exception) {
            Log.e("Zeron", "core start failed", e)
            false
        }
    }

    @Volatile
    private var phoneHostUp = false

    /**
     * Agents' phone tools: this phone hosts its own device room while the person has them
     * on. Safe to call again; a no-op signed out, in the demo, or with access switched off.
     */
    fun startPhoneHost() {
        val client = _client.value ?: return
        if (client.isDemo()) return
        val settings = sh.zeron.android.phone.PhoneSettings(app)
        if (launch.phoneHost) settings.enabled = true
        if (!settings.enabled) return
        try {
            client.startPhoneHost(sh.zeron.android.phone.PhoneTools(app, settings), settings.keepaliveSecs.toUInt())
            phoneHostUp = true
        } catch (e: Exception) {
            Log.e("Zeron", "phone host failed", e)
        }
    }

    fun stopPhoneHost() {
        phoneHostUp = false
        _client.value?.stopPhoneHost()
    }

    /**
     * Start from the stored sign-in with no screen (the accessibility service binds, a push
     * arrives): the core and the phone host, nothing drawn.
     */
    fun bootHeadless() {
        if (_client.value == null) {
            boot(rigLaunch(launch))
            // Nobody is looking: let the workspace sockets rest (registry, previews, chats each
            // ping and keep the radio up), leaving only the phone link's own slow keepalive.
            val visible = androidx.lifecycle.ProcessLifecycleOwner.get().lifecycle.currentState
                .isAtLeast(androidx.lifecycle.Lifecycle.State.STARTED)
            if (!visible && _client.value != null) {
                inForeground = false
                _client.value?.onBackground()
                _client.value?.onBackgroundIdle()
                restSoon()
            }
        } else {
            if (!phoneHostUp) startPhoneHost()
            restSoon()
        }
    }

    /**
     * Sockets the core opens a moment after a start (previews, rooms) are let go again: nobody
     * is looking, so only the phone link's own slow keepalive may keep the radio up.
     */
    fun restSoon() {
        val visible = androidx.lifecycle.ProcessLifecycleOwner.get().lifecycle.currentState
            .isAtLeast(androidx.lifecycle.Lifecycle.State.STARTED)
        if (visible || carConnected) return
        main.removeCallbacks(rest)
        main.postDelayed(rest, 12_000)
    }

    /** The keepalive setting changed (or access was switched on): start over with the new one. */
    fun restartPhoneHost() {
        stopPhoneHost()
        startPhoneHost()
    }

    /**
     * Debuggable builds only: a rig's dev sign-in (`--es dev-user … --es edge …`) is kept so a
     * headless start (no activity to carry the extras) signs in the same way.
     */
    private fun rigLaunch(options: LaunchOptions): LaunchOptions {
        if (app.applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE == 0) return options
        val prefs = app.getSharedPreferences("rig", 0)
        options.dev?.let { (user, org) ->
            prefs.edit().putString("user", user).putString("org", org).putString("edge", options.edge).apply()
            return options
        }
        val user = prefs.getString("user", null) ?: return options
        val org = prefs.getString("org", null) ?: return options
        return options.copy(dev = user to org, edge = prefs.getString("edge", null))
    }

    fun startDemo() {
        start(Credentials.Demo(demoOptions()))
    }

    val edgeUrl: String get() = launch.edge ?: BuildConfig.EDGE_URL_OVERRIDE.ifEmpty { authProductionEdgeUrl() }

    private val deviceId: String
        get() {
            val prefs = app.getSharedPreferences("device", 0)
            prefs.getString("deviceId", null)?.let { return it }
            val id = "android-" + UUID.randomUUID().toString().take(8)
            prefs.edit().putString("deviceId", id).apply()
            return id
        }

    private fun deviceName(): String =
        Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL

    fun beginSignIn(): String {
        val state = UUID.randomUUID().toString()
        authState = state
        return workosAuthorizeUrl(state)
    }

    fun handleCallback(url: String) {
        when (val cb = parseAuthCallback(url)) {
            is AuthCallback.Code -> {
                if (authState == null || cb.state != authState) {
                    signInError.value = "Sign-in was interrupted. Try again."
                    return
                }
                authState = null
                scope.launch { signIn(cb.code) }
            }
            is AuthCallback.Error -> signInError.value = cb.description ?: cb.error
            null -> Unit
        }
    }

    private suspend fun signIn(code: String) {
        try {
            val exchange = authExchangeCode(edgeUrl, code)
            val orgs = authListOrgs(edgeUrl, exchange.tokens.accessToken)
            if (orgs.isEmpty()) {
                signInError.value = "This account isn't in an organization yet."
                return
            }
            val org = if (orgs.size == 1) orgs[0] else {
                val choice = CompletableDeferred<AuthOrg?>()
                orgChoice.value = orgs to choice
                choice.await().also { orgChoice.value = null } ?: return
            }
            val tokens = authRefresh(edgeUrl, exchange.tokens.refreshToken, org.organizationId)
            val user = exchange.user
            val name = listOfNotNull(user.firstName, user.lastName).map { it.trim() }.filter { it.isNotEmpty() }.joinToString(" ")
            credentials.profile = CredentialStore.Profile(name.ifEmpty { null }, user.email, org.name)
            if (!start(Credentials.WorkOs(user.id, org.organizationId, tokens))) {
                signInError.value = "Couldn't open your workspace. Try signing in again."
            }
        } catch (e: Exception) {
            signInError.value = e.message ?: "Sign-in failed"
        }
    }

    private fun backfillProfile() {
        val stored = credentials.stored() as? Credentials.WorkOs ?: return
        if (credentials.profile.orgName != null) return
        scope.launch {
            val orgs = runCatching { authListOrgs(edgeUrl, stored.tokens.accessToken) }.getOrNull() ?: return@launch
            val org = orgs.firstOrNull { it.organizationId == stored.orgId } ?: return@launch
            credentials.profile = credentials.profile.copy(orgName = org.name)
            refreshWorkspace()
        }
    }

    fun signOut() = signOutLocally(forget = true)

    private fun signOutLocally(forget: Boolean) {
        voice.stop()
        val wasDemo = isDemo
        endDeliveryHold()
        lastDeliveryActivity = 0L
        terminals.signOut()
        cloud.reset()
        sh.zeron.android.ui.DeviceAccountsCache.reset()
        _client.value?.shutdown()
        _client.value = null
        heldDeletes.values.forEach { it.cancel() }
        heldDeletes.clear()
        rawWorkspace = null
        _workspace.value = null
        _connectivity.value = null
        if (!wasDemo) {
            credentials.clear()
            if (forget) coreDir.deleteRecursively()
        }
        lastDraft = NewSessionDraft()
        newSessionText = ""
        newSessionAttachments = emptyList()
    }

    val accountName: String
        get() = when {
            isDemo -> "Demo"
            _client.value == null -> "Signed out"
            else -> credentials.profile.let { it.name ?: privateText(it.email) ?: "Signed in" }
        }

    val accountDetail: String
        get() = if (isDemo) "Offline demo workspace" else credentials.profile.let { p ->
            listOfNotNull(if (p.name != null) privateText(p.email) else null, p.orgName).joinToString(" · ").ifEmpty { "Zeron account" }
        }

    private fun handle(event: ClientEvent) {
        when (event) {
            is ClientEvent.WorkspaceChanged -> scheduleRefresh()
            is ClientEvent.SessionChanged -> _sessionEvents.tryEmit(event.chatId)
            is ClientEvent.ComposerChanged -> _sessionEvents.tryEmit(event.chatId)
            is ClientEvent.ConnectivityChanged -> _connectivity.value = event.connectivity
            is ClientEvent.AuthRefreshed -> credentials.updateTokens(event.tokens)
            is ClientEvent.AuthExpired -> signOutLocally(forget = false)
        }
    }

    private fun scheduleRefresh() {
        val client = _client.value ?: return
        snapshots.schedule(client, ::sweepFreshSideChats)
    }

    /** Rebuild now, on the main thread (explicit refreshes the caller reads back). */
    fun refreshWorkspace() {
        val client = _client.value ?: return
        snapshots.refresh(client)
        sweepFreshSideChats()
    }

    private var inForeground = true

    private val rest = object : Runnable {
        override fun run() {
            if (inForeground) return
            if (voice.live) main.postDelayed(this, REST_RECHECK_MS) else _client.value?.onBackgroundIdle()
        }
    }

    fun onForeground() {
        inForeground = true
        main.removeCallbacks(rest)
        endDeliveryHold()
        _client.value?.onForeground()
        refreshWorkspace()
    }

    private var lastDeliveryActivity = 0L

    fun noteDeliveryActivity() {
        lastDeliveryActivity = SystemClock.elapsedRealtime()
    }

    fun onBackground() {
        inForeground = false
        endDeliveryHold()
        val recent = lastDeliveryActivity != 0L && SystemClock.elapsedRealtime() - lastDeliveryActivity < 120_000
        val pending = _workspace.value?.let { ws ->
            (ws.front.pinned + ws.front.sections.flatMap { it.sessions } + ws.front.recent)
                .any { it.sendState == SendState.SENDING || it.sendState == SendState.QUEUED }
        } == true
        if (_client.value != null && !isDemo && (recent || pending)) DeliveryService.hold(app, 25_000)
        // A car screen keeps the workspace live with the app behind it.
        if (!carConnected) {
            _client.value?.onBackground()
            main.removeCallbacks(rest)
            main.postDelayed(rest, REST_AFTER_MS)
        }
    }

    private var carConnected = false

    /** Android Auto connected or left: it counts as the app being in use. */
    fun onCarConnected(connected: Boolean) {
        if (carConnected == connected) return
        carConnected = connected
        if (connected) {
            main.removeCallbacks(rest)
            _client.value?.onForeground()
            refreshWorkspace()
        } else if (!androidx.lifecycle.ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(androidx.lifecycle.Lifecycle.State.STARTED)) {
            _client.value?.onBackground()
            main.removeCallbacks(rest)
            main.postDelayed(rest, REST_AFTER_MS)
        }
    }

    private fun endDeliveryHold() = DeliveryService.release(app)

    suspend fun refresh(minimum: Long = 600, maximum: Long = 3_000) {
        val started = SystemClock.elapsedRealtime()
        val before = _workspace.value
        onForeground()
        withTimeoutOrNull(maximum) {
            combine(_workspace, _connectivity) { ws, c -> ws to c }.first { (ws, c) ->
                ws != before && c?.state != ConnectivityState.RECONNECTING && c?.state != ConnectivityState.OFFLINE
            }
        }
        val wait = minimum - (SystemClock.elapsedRealtime() - started)
        if (wait > 0) delay(wait)
    }

    private val networkPath = NetworkPathTracker(
        setOnline = {
            Log.i("Zeron", "network: ${if (it) "online" else "no path"}")
            _client.value?.setNetworkOnline(it)
        },
        pathChanged = {
            Log.i("Zeron", "network: path changed")
            _client.value?.networkPathChanged()
        },
    )

    private fun watchNetwork() {
        val cm = app.getSystemService(ConnectivityManager::class.java) ?: return
        networkPath.seed(cm.activeNetwork?.let { n -> cm.getNetworkCapabilities(n)?.let { networkShape(n, it) } })
        cm.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                val shape = networkShape(network, capabilities)
                main.post { networkPath.update(shape) }
            }

            override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
                main.post { networkPath.setBlocked(blocked) }
            }

            override fun onLost(network: Network) {
                main.post { networkPath.update(null) }
            }
        })
    }

    private inline fun attempt(what: String, body: () -> Unit) {
        try {
            body()
        } catch (e: Exception) {
            Log.w("Zeron", "$what failed", e)
        }
    }

    fun setPinned(id: String, pinned: Boolean, undoable: Boolean = true) {
        attempt("pin") {
            val c = _client.value ?: return
            if (pinned) c.pinSession(id) else c.unpinSession(id)
        }
        if (undoable) toast(if (pinned) "Pinned" else "Unpinned", "Undo") { setPinned(id, !pinned, undoable = false) }
    }

    fun archive(id: String) {
        attempt("archive") { _client.value?.archiveSession(id) }
        toast("Archived", "Undo") { unarchive(id) }
    }

    /** Several at once (select mode), with one Undo. */
    fun archive(ids: List<String>) {
        if (ids.size == 1) return archive(ids[0])
        ids.forEach { id -> attempt("archive") { _client.value?.archiveSession(id) } }
        toast("${ids.size} sessions archived", "Undo") { ids.forEach(::unarchive) }
    }

    fun unarchive(ids: List<String>) {
        ids.forEach(::unarchive)
        toast(if (ids.size == 1) "Unarchived" else "${ids.size} sessions unarchived", "Undo") {
            ids.forEach { id -> attempt("archive") { _client.value?.archiveSession(id) } }
        }
    }

    /** Pins all of [ids], or unpins them all when every one is pinned already. */
    fun togglePins(ids: List<String>) {
        val rows = ids.mapNotNull(::row)
        val pin = rows.any { !it.pinned }
        val changed = rows.filter { it.pinned != pin }.map { it.id }
        if (changed.size == 1) return setPinned(changed[0], pin)
        changed.forEach { setPinned(it, pin, undoable = false) }
        toast("${changed.size} sessions ${if (pin) "pinned" else "unpinned"}", "Undo") { changed.forEach { setPinned(it, !pin, undoable = false) } }
    }

    fun move(ids: List<String>, toSection: String?) {
        if (ids.size == 1) return move(ids[0], toSection)
        val from = ids.associateWith { row(it)?.sectionId }
        ids.forEach { move(it, toSection, undoable = false) }
        val name = toSection?.let { s -> _workspace.value?.front?.sections?.firstOrNull { it.id == s }?.name }
        toast(if (name != null) "${ids.size} sessions moved to $name" else "${ids.size} sessions moved out of their sections", "Undo") {
            from.forEach { (id, section) -> move(id, section, undoable = false) }
        }
    }

    /** Snoozes a chat on every device until [untilMs]. It wakes early if it needs you or fails. */
    fun sleep(ids: List<String>, untilMs: Long, label: String) {
        val failed = ids.count { id -> runCatching { _client.value?.sleepSession(id, untilMs) }.onFailure { Log.w("Zeron", "sleep failed", it) }.isFailure }
        if (failed == ids.size) return toast("Couldn't snooze ${if (ids.size == 1) "this chat" else "these chats"}")
        toast(if (ids.size == 1) "Snoozed until $label" else "${ids.size} chats snoozed until $label", "Undo") { wake(ids, quiet = true) }
    }

    fun wake(ids: List<String>, quiet: Boolean = false) {
        ids.forEach { id -> runCatching { _client.value?.sleepSession(id, null) }.onFailure { Log.w("Zeron", "wake failed", it) } }
        if (!quiet) toast(if (ids.size == 1) "Woken up" else "${ids.size} chats woken up")
    }

    /** Marks [ids] read once their Undo has passed: the core has no way to mark a chat unread again. */
    fun markSeenWithUndo(ids: List<String>) {
        if (ids.isEmpty()) return
        val timer = scope.launch {
            kotlinx.coroutines.delay(UNDO_HOLD_MS)
            ids.forEach { markSeen(it) }
            heldSeen.removeAll(ids.toSet())
            _heldSeenFlow.value = heldSeen.toSet()
        }
        heldSeen.addAll(ids)
        _heldSeenFlow.value = heldSeen.toSet()
        toast(if (ids.size == 1) "Marked read" else "${ids.size} marked read", "Undo") {
            timer.cancel()
            heldSeen.removeAll(ids.toSet())
            _heldSeenFlow.value = heldSeen.toSet()
        }
    }

    private val heldSeen = LinkedHashSet<String>()
    private val _heldSeenFlow = MutableStateFlow<Set<String>>(emptySet())
    /** Chats marked read whose Undo is still on screen: lists show them as read already. */
    val heldSeenIds: StateFlow<Set<String>> = _heldSeenFlow.asStateFlow()

    /** Asks a chat whose run failed to try again. */
    fun retry(id: String) {
        val client = _client.value ?: return
        try {
            val handle = client.session(id) ?: client.openSession(id)
            try {
                handle.send(SendRequest("Try again.", emptyList(), null, BusyPolicy.QUEUE))
            } finally {
                handle.close()
            }
            noteDeliveryActivity()
            toast("Asked it to try again")
        } catch (e: Exception) {
            Log.w("Zeron", "retry failed", e)
            toast("Couldn't reach it to retry")
        }
    }

    fun unarchive(id: String) = attempt("unarchive") { _client.value?.unarchiveSession(id) }
    fun rename(id: String, title: String) = attempt("rename") { _client.value?.renameSession(id, title) }
    fun markSeen(id: String) = attempt("seen") { _client.value?.markSeen(id) }
    fun setSectionCollapsed(id: String, collapsed: Boolean) = attempt("collapse") { _client.value?.setSectionCollapsed(id, collapsed) }
    fun move(id: String, toSection: String?, undoable: Boolean = true) {
        val from = row(id)?.sectionId
        attempt("assign") { _client.value?.assignSection(id, toSection) }
        if (!undoable || from == toSection) return
        val name = toSection?.let { s -> _workspace.value?.front?.sections?.firstOrNull { it.id == s }?.name }
        toast(if (name != null) "Moved to $name" else "Moved out of its section", "Undo") { move(id, from, undoable = false) }
    }
    fun movePin(id: String, after: String?, before: String?) = attempt("move pin") { _client.value?.movePin(id, after, before) }
    fun createSection(name: String): String? = try {
        _client.value?.createSection(name)
    } catch (e: Exception) {
        Log.w("Zeron", "section failed", e)
        null
    }
    fun renameSection(id: String, name: String) = attempt("rename section") { _client.value?.renameSection(id, name) }
    fun deleteSection(id: String) = attempt("delete section") { _client.value?.deleteSection(id) }

    /** Renames every checkout of a repository; blank goes back to the folder name. */
    fun renameProject(ids: List<String>, name: String) = attempt("rename project") {
        val c = _client.value ?: return
        ids.forEach { c.renameProject(it, name.trim().ifEmpty { null }) }
    }

    /** Removes the checkouts and their sessions from Zeron. Folders on the devices stay. */
    fun deleteProject(ids: List<String>) {
        attempt("delete project") {
            val c = _client.value ?: return
            ids.forEach { c.deleteProject(it) }
        }
        toast(if (ids.size == 1) "Project removed" else "Project removed from ${ids.size} devices")
    }

    fun renameDevice(id: String, name: String) {
        val c = _client.value ?: return
        try {
            c.renameDevice(id, name)
        } catch (e: Exception) {
            Log.w("Zeron", "rename device failed", e)
            toast("Couldn't rename it")
        }
    }

    /** Drops an offline computer from the workspace; its sessions stay. */
    fun removeDevice(id: String, name: String) {
        val c = _client.value ?: return
        try {
            c.removeDevice(id)
            toast("Removed $name")
        } catch (e: Exception) {
            Log.w("Zeron", "remove device failed", e)
            toast(removeDeviceError(e.message.orEmpty()))
        }
    }

    fun row(id: String): SessionRow? = _client.value?.sessionRow(id)

    fun delete(id: String) = attempt("delete") {
        _client.value?.deleteSession(id)
        drafts.save(id, "")
        refreshWorkspace()
    }

    /**
     * Deletes [ids] once their Undo has had its time: the rows leave every list now, and the
     * delete is sent only when the snackbar ends without Undo (there is no undelete).
     */
    fun deleteWithUndo(ids: List<String>) {
        val fresh = ids.filter { it !in heldDeletes }
        if (fresh.isEmpty()) return
        val timer = scope.launch {
            kotlinx.coroutines.delay(UNDO_HOLD_MS)
            for (id in fresh) {
                heldDeletes.remove(id)
                delete(id)
            }
            republish()
        }
        for (id in fresh) heldDeletes[id] = timer
        republish()
        toast(if (fresh.size == 1) "Session deleted" else "${fresh.size} sessions deleted", "Undo") {
            timer.cancel()
            fresh.forEach { heldDeletes.remove(it) }
            republish()
        }
    }

    fun isDeleting(id: String) = id in heldDeletes

    private fun republish() {
        _workspace.value = rawWorkspace?.hiding(heldDeletes.keys)
    }

    fun deviceName(deviceId: String): String =
        _workspace.value?.devices?.firstOrNull { it.id == deviceId }?.name ?: "its computer"

    val cloud = CloudStore(scope, { _client.value }, { refreshWorkspace() })

    val browser = BrowserReturns()

    val cloudOffered: Boolean get() = if (isDemo) launch.cloud else cloud.available

    val terminals = TerminalStore(app) { _client.value }

    fun sideChats(chatId: String): List<SessionRow> =
        sh.zeron.android.ui.sideChatsOf(_client.value?.childSessions(chatId).orEmpty())

    fun stopEverything(chatId: String) {
        val client = _client.value ?: return
        try {
            val handle = client.session(chatId) ?: client.openSession(chatId)
            try {
                handle.stopEverything()
            } finally {
                handle.close()
            }
        } catch (e: Exception) {
            Log.w("Zeron", "stop everything failed", e)
            toast("Couldn't stop it")
        }
    }

    fun sessionSubagents(chatId: String): List<uniffi.zeron_core.SubagentRow> {
        val client = _client.value ?: return emptyList()
        if ("--sub--" in chatId) return emptyList()
        val handle = client.session(chatId) ?: runCatching { client.openSession(chatId) }.getOrNull()
        return handle?.subagents().orEmpty()
    }

    private var freshSideChats: Set<String> = settings.getStringSet("freshSideChats", emptySet())!!.toSet()
        set(value) {
            field = value
            settings.edit().putStringSet("freshSideChats", value).apply()
        }

    fun isFreshSideChat(id: String) = id in freshSideChats
    fun forgetFreshSideChat(id: String) { freshSideChats = freshSideChats - id }

    val openChats = HashSet<String>()

    private fun sweepFreshSideChats() {
        if (freshSideChats.isEmpty()) return
        val now = System.currentTimeMillis()
        for (id in freshSideChats) {
            val row = row(id) ?: continue
            if (row.preview != null) {
                forgetFreshSideChat(id)
            } else if (id !in openChats && now - row.createdAtMs > 60_000) {
                forgetFreshSideChat(id)
                delete(id)
            }
        }
    }

    fun createSideChat(parentId: String): String? = try {
        _client.value?.createSideChat(parentId)?.also {
            freshSideChats = freshSideChats + it
            refreshWorkspace()
        }
    } catch (e: Exception) {
        Log.w("Zeron", "side chat failed", e)
        null
    }

    suspend fun forkSideChat(sourceId: String): String {
        val client = _client.value ?: throw uniffi.zeron_core.CoreException.Closed()
        return client.forkSideChat(sourceId).also { refreshWorkspace() }
    }

    val composerSinks = HashMap<String, (String) -> Unit>()

    fun appendToComposer(chatId: String, text: String) {
        composerSinks[chatId]?.let { return it(text) }
        val draft = drafts.load(chatId)
        drafts.save(chatId, if (draft.isEmpty()) text else draft + "\n" + text)
    }

    private var unsentCloudChat: Pair<String, String>? = null

    suspend fun createCloudSession(draft: NewSessionDraft, text: String, attachments: List<uniffi.zeron_core.OutgoingAttachment>): String {
        val client = _client.value ?: throw uniffi.zeron_core.CoreException.Closed()
        val spaceId = draft.projectId ?: throw uniffi.zeron_core.CoreException.InvalidArgument("Choose a project")
        val config = ChatConfig(draft.harness, draft.model, draft.effort, emptyMap(), SandboxLevel.WORKSPACE_WRITE, draft.access, draft.plan)
        val key = "$spaceId|${draft.branch.orEmpty()}|${draft.harness}|${draft.model.orEmpty()}"
        val chatId = unsentCloudChat?.takeIf { it.first == key && client.sessionRow(it.second) != null }?.second
            ?: client.createCloudSession(spaceId, config, draft.branch, null).also { unsentCloudChat = key to it }
        client.openSession(chatId).send(SendRequest(text, attachments, null, BusyPolicy.QUEUE))
        unsentCloudChat = null
        noteDeliveryActivity()
        refreshWorkspace()
        return chatId
    }

    fun createSession(draft: NewSessionDraft, text: String, attachments: List<uniffi.zeron_core.OutgoingAttachment> = emptyList()): String? {
        val client = _client.value ?: return null
        val target = when {
            draft.projectId != null -> SessionTarget.Project(draft.projectId)
            draft.hostId != null -> SessionTarget.Projectless(draft.hostId)
            else -> return null
        }
        val config = ChatConfig(draft.harness, draft.model, draft.effort, emptyMap(), SandboxLevel.WORKSPACE_WRITE, draft.access, draft.plan)
        return try {
            val chatId = client.createSession(NewSession(target, config, if (draft.worktree) null else draft.branch, null, null))
            val handle = client.openSession(chatId)
            val project = _workspace.value?.projects?.firstOrNull { it.id == draft.projectId }
            val worktree = if (draft.worktree && project != null) WorktreeSpec(project.path, draft.branch ?: "HEAD", project.id) else null
            handle.send(SendRequest(text, attachments, worktree, BusyPolicy.QUEUE))
            noteDeliveryActivity()
            refreshWorkspace()
            chatId
        } catch (e: Exception) {
            Log.w("Zeron", "create session failed", e)
            null
        }
    }
}

private const val REST_AFTER_MS = 30_000L

/** How often idle sessions are looked for while the app is open. */
private const val IDLE_SWEEP_EVERY_MS = 5 * 60_000L

/** How long a delete waits for Undo: a little past the snackbar's long duration (10 s). */
internal const val UNDO_HOLD_MS = 10_500L

/** [this] without the rows in [ids], wherever they are listed. */
internal fun WorkspaceSnapshot.hiding(ids: Set<String>): WorkspaceSnapshot {
    if (ids.isEmpty()) return this
    fun List<SessionRow>.keep() = if (none { it.id in ids }) this else filter { it.id !in ids }
    return copy(
        front = front.copy(
            pinned = front.pinned.keep(),
            sections = front.sections.map { it.copy(sessions = it.sessions.keep()) },
            recent = front.recent.keep(),
        ),
        projects = projects.map { it.copy(sessions = it.sessions.keep()) },
        projectless = projectless.keep(),
        pullRequests = pullRequests.copy(open = pullRequests.open.keep(), merged = pullRequests.merged.keep(), closed = pullRequests.closed.keep()),
        archived = archived.keep(),
    )
}
private const val REST_RECHECK_MS = 60_000L

class Toast(val message: String, val action: String? = null, val run: (() -> Unit)? = null)

data class ProjectGroup(val id: String, val name: String, val sessions: List<SessionRow>)

fun projectGroups(rows: List<SessionRow>, projects: List<ProjectView>): List<ProjectGroup> {
    val byId = HashMap<String, ProjectView>()
    for (p in projects) byId.putIfAbsent(p.id, p)
    val groups = LinkedHashMap<String, Pair<String, MutableList<SessionRow>>>()
    for (row in rows) {
        val ref = row.project
        val (id, name) = if (ref != null) {
            val project = byId[ref.id]
            ("project:" + (project?.groupKey ?: ref.id)) to (project?.groupName ?: ref.name)
        } else {
            ("home:" + row.deviceId) to (row.deviceName?.let { "Home · $it" } ?: "Home")
        }
        groups.getOrPut(id) { name to mutableListOf() }.second.add(row)
    }
    return groups.map { (id, v) -> ProjectGroup(id, v.first, v.second) }
}

data class NewSessionDraft(
    val projectId: String? = null,
    val hostId: String? = null,
    val harness: String = "claude-code",
    val model: String? = null,
    val effort: String? = null,
    val branch: String? = null,
    val worktree: Boolean = false,
    val cloud: Boolean = false,
    /** Null: the engine's default (full access). */
    val access: uniffi.zeron_core.AccessMode? = null,
    val plan: Boolean = false,
)

/** Moved to project [id] as picking it on New session does: its own host and branch, Cloud if it only runs there. */
fun NewSessionDraft.inProject(id: String, projects: List<ProjectView>?): NewSessionDraft =
    if (id == projectId) this
    else copy(projectId = id, hostId = null, branch = null, cloud = projects?.firstOrNull { it.id == id }?.isCloud == true)

/** Why the core refused to remove a device, in words (its reasons are codes). */
internal fun removeDeviceError(message: String): String = when {
    "device_online" in message -> "It's online, so it would come right back. Quit Zeron on it first."
    "cloud_device" in message -> "Cloud machines are managed on the Cloud page."
    "this_device" in message -> "This phone can't remove itself."
    else -> "Couldn't remove it"
}
