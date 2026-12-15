package sh.zeron.android.ui

import android.net.Uri
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import sh.zeron.android.core.AppModel
import sh.zeron.android.core.inProject
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import sh.zeron.android.design.ZeronTheme

@Composable
fun ZeronRoot(model: AppModel) {
    val appearance by model.appearance.collectAsState()
    ZeronTheme(appearance) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            val client by model.client.collectAsState()
            Box(Modifier.fillMaxSize()) {
                AnimatedContent(client != null, transitionSpec = { fadeIn() togetherWith fadeOut() }, label = "root") { signedIn ->
                    if (signedIn) MainNav(model) else SignInScreen(model)
                }
                sh.zeron.android.voice.VoiceHost(model.voice)
            }
        }
    }
}

object Routes {
    const val HOME = "home"
    const val CHAT = "chat/{id}"
    const val NEW = "new"
    const val SEARCH = "search"
    const val SETTINGS = "settings"
    const val ARCHIVED = "archived"
    const val VOICE = "voice"
    const val VOICE_SETTINGS = "voice-settings"
    const val PHONE_ACCESS = "phone-access"
    const val PROVIDERS = "providers?target={target}"
    const val MCP_SERVERS = "mcp-servers"
    const val CLOUD = "cloud"
    const val BILLING = "billing"
    const val CLOUD_REPOS = "cloud-repos"
    const val ACCOUNTS = "accounts/{target}?signin={signin}"
    const val WELCOME = "welcome?step={step}"
    const val TERMINAL = "terminal/{chat}?id={id}"
    const val SUBAGENT = "subagent/{parent}/{doc}?title={title}&running={running}"
    fun chat(id: String) = "chat/$id"
    fun providers(target: String?) = "providers" + (target?.let { "?target=${Uri.encode(it)}" } ?: "")
    fun accounts(target: String, signIn: Boolean) = "accounts/${Uri.encode(target)}?signin=$signIn"
    fun welcome(step: String?) = "welcome" + (step?.let { "?step=${Uri.encode(it)}" } ?: "")
    fun terminal(chat: String, id: String?) = "terminal/${Uri.encode(chat)}" + (id?.let { "?id=${Uri.encode(it)}" } ?: "")
    fun subagent(parent: String, doc: String, title: String, running: Boolean) =
        "subagent/${Uri.encode(parent)}/${Uri.encode(doc)}?title=${Uri.encode(title)}&running=$running"
}

@Composable
private fun MainNav(model: AppModel) {
    val nav = rememberNavController()
    val context = androidx.compose.ui.platform.LocalContext.current
    androidx.compose.foundation.layout.BoxWithConstraints(Modifier.fillMaxSize()) {
    val wide = maxWidth >= 700.dp && maxHeight >= 480.dp
    val roomy = maxWidth >= 1100.dp
    val sidebarWidth = if (maxWidth < 1000.dp) 320.dp else 380.dp
    val shell = remember { TabletShellState() }
    val open: (String) -> Unit = { id -> if (wide) shell.select(id) else nav.navigate(Routes.chat(id)) }
    // Phones: chat history in a drawer (swipe right, or the chat header's button); swipe left goes home.
    val history = remember { HistoryDrawerState() }
    val homeSwipe = remember { HomeSwipeState() }
    val scope = rememberCoroutineScope()
    val entry by nav.currentBackStackEntryAsState()
    val route = entry?.destination?.route
    val activeChat = if (route == Routes.CHAT) entry?.arguments?.getString("id") else null
    val openHistory: () -> Unit = { scope.launch { history.open() } }
    var homeTab by rememberSaveable { mutableStateOf(HomeTab.Sessions) }
    // The drawer's "New session" while New session is already open.
    val newSessionProject = remember { MutableSharedFlow<String?>(extraBufferCapacity = 1) }
    LaunchedEffect(wide) {
        if (!wide) {
            val id = shell.selected ?: return@LaunchedEffect
            shell.select(null)
            nav.navigate(Routes.chat(id))
        } else {
            val entry = nav.currentBackStackEntry ?: return@LaunchedEffect
            if (entry.destination.route == Routes.CHAT) {
                val id = entry.arguments?.getString("id")
                nav.popBackStack(Routes.HOME, inclusive = false)
                shell.select(id)
            }
        }
    }
    LaunchedEffect(Unit) {
        val route = model.launch.route ?: return@LaunchedEffect
        val parts = route.split(':')
        when (parts[0]) {
            "new" -> if (wide) shell.newSession() else nav.navigate(Routes.NEW)
            "search" -> if (wide) shell.searching = true else nav.navigate(Routes.SEARCH)
            "settings", "more" -> if (wide) shell.settings = Routes.SETTINGS else nav.navigate(Routes.SETTINGS)
            "archived" -> nav.navigate(Routes.ARCHIVED)
            "inbox" -> homeTab = HomeTab.Inbox
            "fleet" -> homeTab = HomeTab.Fleet
            "chat" -> open(route.removePrefix("chat:"))
            "welcome" -> nav.navigate(Routes.welcome(parts.getOrNull(1)))
            "cloud", "billing", "providers", "accounts" -> {
                val target = when {
                    parts[0] == "cloud" && parts.getOrNull(1) == "billing" -> Routes.BILLING
                    parts[0] == "cloud" && parts.getOrNull(1) == "repos" -> Routes.CLOUD_REPOS
                    parts[0] == "cloud" -> Routes.CLOUD
                    parts[0] == "billing" -> Routes.BILLING
                    parts[0] == "providers" -> Routes.providers(parts.getOrNull(1))
                    else -> Routes.accounts(route.removePrefix("accounts:"), signIn = false)
                }
                if (wide) shell.settings = target else nav.navigate(target)
            }
        }
    }
    val client by model.client.collectAsState()
    LaunchedEffect(client) {
        if (client != null && model.launch.route == null && shouldShowOnboarding(context, model)) nav.navigate(Routes.welcome(null))
    }
    LaunchedEffect(Unit) {
        model.voice.stageRequests.collect {
            if (nav.currentDestination?.route != Routes.VOICE) nav.navigate(Routes.VOICE) { launchSingleTop = true }
        }
    }
    var companionPending by rememberSaveable { mutableStateOf(model.launch.companion) }
    var sendPending by rememberSaveable { mutableStateOf(model.launch.sendOnOpen) }

    @Composable
    fun Session(id: String, onBack: () -> Unit, beside: Boolean = false) {
        val launchChat = model.launch.route?.removePrefix("chat:")
        SessionScreen(
            model,
            id,
            onBack = onBack,
            onOpenVoice = { nav.navigate(Routes.VOICE) { launchSingleTop = true } },
            onVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
            onOpenSideChat = { side -> if (beside) shell.push(id, InspectorPage.SideChat(side)) else nav.navigate(Routes.chat(side)) },
            onOpenChat = { chat -> if (beside) shell.select(chat) else nav.navigate(Routes.chat(chat)) },
            onOpenTerminal = { chat, terminal -> if (beside) shell.push(chat, InspectorPage.Terminal(terminal)) else nav.navigate(Routes.terminal(chat, terminal)) },
            onOpenSubagent = { parent, doc, title, running ->
                if (beside) shell.push(id, InspectorPage.Subagent(parent, doc, title, running)) else nav.navigate(Routes.subagent(parent, doc, title, running))
            },
            openCompanion = companionPending?.takeIf { id == launchChat }?.also { companionPending = null },
            sendOnOpen = sendPending?.takeIf { id == launchChat }?.also { sendPending = null },
            onOpenAccounts = { target, signIn -> nav.navigate(Routes.accounts(target.encode(), signIn)) },
            onOpenBilling = { if (wide) shell.settings = Routes.BILLING else nav.navigate(Routes.BILLING) },
            onShowCompanions = if (beside) ({ section -> shell.toggleCompanions(id, section) }) else null,
            onOpenHistory = if (beside) null else openHistory,
        )
    }

    val toastHosts = remember { ToastHosts() }
    androidx.compose.runtime.CompositionLocalProvider(LocalToastHosts provides toastHosts) {
    Box(
        Modifier.fillMaxSize().swallowSidewaysDrags().onPreviewKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown || !(e.isCtrlPressed || e.isMetaPressed)) return@onPreviewKeyEvent false
            val chat = if (wide) shell.selected else nav.currentBackStackEntry?.takeIf { it.destination.route == Routes.CHAT }?.arguments?.getString("id")
            when {
                e.key == Key.N -> true.also { if (wide) shell.newSession() else nav.navigate(Routes.NEW) }
                e.key == Key.F && e.isShiftPressed -> true.also { if (wide) shell.searching = true else nav.navigate(Routes.SEARCH) }
                e.key == Key.B && wide -> true.also { shell.sidebar = !shell.sidebar }
                e.key == Key.J && chat != null -> true.also {
                    val live = model.terminals.tabs(chat).firstOrNull { it.isLive }?.ref?.id
                    if (wide) shell.push(chat, InspectorPage.Terminal(live)) else nav.navigate(Routes.terminal(chat, live))
                }
                e.key == Key.Zero && e.isAltPressed && chat != null && wide -> true.also { shell.toggleCompanions(chat, null) }
                else -> false
            }
        },
    ) {
    HistoryDrawerHost(
        history,
        enabled = historyDrawerOn(route, wide),
        home = homeSwipe,
        page = entry?.id,
        onSwipeHome = if (swipesHome(route, wide)) ({ nav.popBackStack(Routes.HOME, inclusive = false) }) else null,
        drawer = {
            HistoryDrawerContent(
                model,
                history,
                activeId = activeChat,
                onNewSession = { projectId ->
                    scope.launch { history.close() }
                    if (route == Routes.NEW) {
                        // Already there: keep what's typed, switch to the drawer's project.
                        newSessionProject.tryEmit(projectId)
                    } else {
                        // A drawer filtered to one project starts the chat there.
                        if (projectId != null) model.lastDraft = model.lastDraft.inProject(projectId, model.workspace.value?.projects)
                        nav.navigate(Routes.NEW) { popUpTo(Routes.HOME) }
                    }
                },
                onPick = { id ->
                    scope.launch { history.close() }
                    if (id != activeChat) nav.navigate(Routes.chat(id)) { popUpTo(Routes.HOME) }
                },
                onSearch = {
                    scope.launch { history.close() }
                    nav.navigate(Routes.SEARCH)
                },
                onSettings = {
                    scope.launch { history.close() }
                    nav.navigate(Routes.SETTINGS) { popUpTo(Routes.HOME) }
                },
            )
        },
    ) {
    NavHost(
        nav,
        startDestination = Routes.HOME,
        // A page swiped home is popped part way off: it finishes its slide over Home, which is
        // simply there. Other pops keep NavHost's default fades.
        popEnterTransition = { if (homeSwipe.leaving(initialState.id)) EnterTransition.None else fadeIn(tween(700)) },
        popExitTransition = { if (homeSwipe.leaving(initialState.id)) homeSwipe.exit() else fadeOut(tween(700)) },
    ) {
        composable(Routes.HOME) {
            if (!wide) {
                Home(
                    model,
                    open,
                    onSettings = { nav.navigate(Routes.SETTINGS) },
                    onSearch = { nav.navigate(Routes.SEARCH) },
                    onNew = { nav.navigate(Routes.NEW) },
                    onArchived = { nav.navigate(Routes.ARCHIVED) },
                    onVoice = { nav.navigate(Routes.VOICE) { launchSingleTop = true } },
                    onVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                    tab = homeTab,
                    onTab = { homeTab = it },
                    onOpenDevice = { d -> nav.navigate(Routes.providers(d.id)) },
                    onNewInProject = { projectId ->
                        model.lastDraft = model.lastDraft.inProject(projectId, model.workspace.value?.projects)
                        nav.navigate(Routes.NEW)
                    },
                )
            } else {
                TabletShell(
                    model,
                    shell,
                    roomy = roomy,
                    sidebarWidth = sidebarWidth,
                    sidebar = {
                        if (shell.searching) {
                            SearchScreen(model, onBack = { shell.searching = false }, onOpen = { id ->
                                shell.searching = false
                                open(id)
                            })
                        } else {
                            Home(
                                model,
                                open,
                                selected = shell.selected,
                                onSettings = { shell.settings = Routes.SETTINGS },
                                onSearch = { shell.searching = true },
                                onNew = { shell.newSession() },
                                onArchived = { shell.settings = Routes.ARCHIVED },
                                onVoice = { nav.navigate(Routes.VOICE) { launchSingleTop = true } },
                                onVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                            )
                        }
                    },
                    session = { id -> Session(id, onBack = { shell.select(null) }, beside = true) },
                    draft = {
                        NewSessionScreen(
                            model,
                            onClose = null,
                            onCreated = { id -> shell.select(id) },
                            onOpenBilling = { shell.settings = Routes.BILLING },
                            focusOnAppear = shell.draftToken > 0,
                        )
                    },
                    page = { chat, page -> InspectorPageContent(model, shell, chat, page) },
                )
            }
        }
        settingsGraph(nav, model, openChat = { id ->
            nav.popBackStack(Routes.HOME, inclusive = false)
            open(id)
        }, openFleet = if (wide) null else ({
            nav.popBackStack(Routes.HOME, inclusive = false)
            homeTab = HomeTab.Fleet
        }))
        composable(Routes.CHAT) { entry ->
            val id = entry.arguments?.getString("id") ?: return@composable
            Box(Modifier.fillMaxSize().homeSwipeLayer(homeSwipe, entry.id)) {
                Session(id, onBack = { nav.popBackStack() })
            }
        }
        composable(
            Routes.TERMINAL,
            arguments = listOf(navArgument("chat") { type = NavType.StringType }, navArgument("id") { type = NavType.StringType; nullable = true }),
        ) { entry ->
            val chat = entry.arguments?.getString("chat") ?: return@composable
            TerminalScreen(
                model,
                chat,
                terminalId = entry.arguments?.getString("id"),
                onBack = { nav.popBackStack() },
                script = if (model.launch.terminalDemo) TERMINAL_DEMO else emptyList(),
            )
        }
        composable(
            Routes.SUBAGENT,
            arguments = listOf(
                navArgument("parent") { type = NavType.StringType },
                navArgument("doc") { type = NavType.StringType },
                navArgument("title") { type = NavType.StringType; defaultValue = "Subagent" },
                navArgument("running") { type = NavType.BoolType; defaultValue = false },
            ),
        ) { entry ->
            val args = entry.arguments ?: return@composable
            SubagentScreen(
                model,
                parentId = args.getString("parent") ?: return@composable,
                docId = args.getString("doc") ?: return@composable,
                title = args.getString("title") ?: "Subagent",
                running = args.getBoolean("running"),
                onBack = { nav.popBackStack() },
                onOpenSubagent = { parent, doc, title, running -> nav.navigate(Routes.subagent(parent, doc, title, running)) },
                onOpenChat = { id -> open(id) },
            )
        }
        composable(Routes.VOICE) {
            sh.zeron.android.voice.VoiceStageScreen(
                model.voice,
                onClose = { nav.popBackStack() },
                onOpenChat = { chatId ->
                    nav.popBackStack()
                    open(chatId)
                },
                wallpaper = model.wallpaper,
            )
        }
        composable(Routes.NEW) { entry ->
            Box(Modifier.fillMaxSize().homeSwipeLayer(homeSwipe, entry.id)) {
                NewSessionScreen(
                    model,
                    onClose = { nav.popBackStack() },
                    onCreated = { id ->
                        nav.popBackStack()
                        open(id)
                    },
                    onOpenBilling = { nav.navigate(Routes.BILLING) },
                    projectPicks = newSessionProject,
                )
            }
        }
        composable(Routes.SEARCH) {
            SearchScreen(model, onBack = { nav.popBackStack() }, onOpen = { id ->
                if (wide) nav.popBackStack()
                open(id)
            })
        }
        composable(Routes.WELCOME, arguments = listOf(navArgument("step") { type = NavType.StringType; nullable = true })) { entry ->
            OnboardingScreen(model, entry.arguments?.getString("step")) { startSession ->
                nav.popBackStack()
                if (startSession) {
                    if (wide) shell.newSession() else nav.navigate(Routes.NEW)
                }
            }
        }
    }
    }
    shell.settings?.let { start ->
        SettingsDialog(model, start, onDismiss = { shell.settings = null }, openChat = { id ->
            shell.settings = null
            open(id)
        })
    }
    Toasts(model, nav, toastHosts, wide)
    }
    }
    }
}

/** Phones: the pages chat history opens over (large screens list sessions beside the chat instead). */
internal fun historyDrawerOn(route: String?, wide: Boolean): Boolean =
    !wide && (route == Routes.CHAT || route == Routes.NEW)

/** Phones: the pages a swipe left takes home. */
internal fun swipesHome(route: String?, wide: Boolean): Boolean = !wide && (route == Routes.CHAT || route == Routes.NEW)

private val TERMINAL_DEMO = listOf("git log --oneline -5", "cargo test -p zeron-veil")

private fun androidx.navigation.NavGraphBuilder.settingsGraph(
    nav: NavHostController,
    model: AppModel,
    openChat: (String) -> Unit,
    onClose: (() -> Unit)? = null,
    openFleet: (() -> Unit)? = null,
) {
    fun back() {
        if (!nav.popBackStack()) onClose?.invoke()
    }
    composable(Routes.SETTINGS) {
        Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
            SettingsScreen(
                model,
                onArchived = { nav.navigate(Routes.ARCHIVED) },
                onOpenVoiceSettings = { nav.navigate(Routes.VOICE_SETTINGS) },
                onOpenPhoneAccess = { nav.navigate(Routes.PHONE_ACCESS) },
                onBack = ::back,
                onOpenProviders = { nav.navigate(Routes.providers(null)) },
                onOpenMcpServers = { nav.navigate(Routes.MCP_SERVERS) },
                onOpenCloud = { nav.navigate(Routes.CLOUD) },
                onOpenBilling = { nav.navigate(Routes.BILLING) },
                onOpenFleet = openFleet,
            )
        }
    }
    composable(Routes.ARCHIVED) {
        ArchivedScreen(model, onBack = ::back, onOpen = openChat)
    }
    composable(Routes.VOICE_SETTINGS) {
        sh.zeron.android.voice.VoiceSettingsScreen(model.voice, onBack = ::back)
    }
    composable(Routes.PHONE_ACCESS) {
        sh.zeron.android.phone.PhoneAccessScreen(model, onBack = ::back)
    }
    composable(Routes.PROVIDERS, arguments = listOf(navArgument("target") { type = NavType.StringType; nullable = true })) { entry ->
        ProvidersScreen(
            model,
            entry.arguments?.getString("target"),
            onBack = ::back,
            onOpenAccounts = { target -> nav.navigate(Routes.accounts(target.encode(), signIn = false)) },
            onOpenCloud = { nav.navigate(Routes.CLOUD) },
        )
    }
    composable(Routes.MCP_SERVERS) {
        McpServersScreen(model, onBack = ::back)
    }
    composable(Routes.CLOUD) {
        CloudSettingsScreen(
            model,
            onBack = ::back,
            onOpenBilling = { nav.navigate(Routes.BILLING) },
            onOpenAccounts = { target -> nav.navigate(Routes.accounts(target.encode(), signIn = false)) },
            onOpenRepoPicker = { nav.navigate(Routes.CLOUD_REPOS) },
        )
    }
    composable(Routes.BILLING) {
        BillingScreen(model, onBack = ::back)
    }
    composable(Routes.CLOUD_REPOS) {
        CloudRepoPickerScreen(model, onBack = ::back, onCreated = { back() })
    }
    composable(
        Routes.ACCOUNTS,
        arguments = listOf(navArgument("target") { type = NavType.StringType }, navArgument("signin") { type = NavType.BoolType; defaultValue = false }),
    ) { entry ->
        val target = entry.arguments?.getString("target")?.let { AccountsTarget.decode(it, model::deviceName) } ?: return@composable
        AgentAccountsScreen(model, target, signIn = entry.arguments?.getBoolean("signin") == true, onBack = ::back)
    }
}

@Composable
private fun SettingsDialog(model: AppModel, start: String, onDismiss: () -> Unit, openChat: (String) -> Unit) {
    androidx.compose.ui.window.Dialog(
        onDismissRequest = onDismiss,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false),
    ) {
        val nav = rememberNavController()
        Surface(
            shape = androidx.compose.foundation.shape.RoundedCornerShape(28.dp),
            color = MaterialTheme.colorScheme.background,
            modifier = Modifier.fillMaxWidth(0.9f).widthIn(max = 720.dp).fillMaxHeight(0.92f),
        ) {
            NavHost(nav, startDestination = start) {
                settingsGraph(nav, model, openChat = openChat, onClose = onDismiss)
            }
        }
    }
}

/**
 * Where toasts show. A bottom sheet is its own window over the page, so a snackbar drawn by the page
 * sits under the sheet's scrim; a sheet that can raise toasts adds its own host ([SheetToasts]).
 */
class ToastHosts {
    internal val sheets = androidx.compose.runtime.mutableStateListOf<SnackbarHostState>()
}

val LocalToastHosts = androidx.compose.runtime.staticCompositionLocalOf<ToastHosts?> { null }

/** Shows toasts inside a bottom sheet while it is open (see [ToastHosts]). */
@Composable
fun SheetToasts(modifier: Modifier = Modifier) {
    val hosts = LocalToastHosts.current ?: return
    val host = remember { SnackbarHostState() }
    androidx.compose.runtime.DisposableEffect(hosts) {
        hosts.sheets.add(host)
        onDispose { hosts.sheets.remove(host) }
    }
    SnackbarHost(host, modifier)
}

@Composable
private fun androidx.compose.foundation.layout.BoxScope.Toasts(model: AppModel, nav: NavHostController, hosts: ToastHosts, wide: Boolean) {
    val page = remember { SnackbarHostState() }
    LaunchedEffect(Unit) {
        model.toasts.collect { toast ->
            page.currentSnackbarData?.dismiss()
            hosts.sheets.forEach { it.currentSnackbarData?.dismiss() }
            val host = hosts.sheets.lastOrNull() ?: page
            launch {
                val result = host.showSnackbar(toast.message, actionLabel = toast.action, withDismissAction = toast.action != null, duration = SnackbarDuration.Long)
                if (result == SnackbarResult.ActionPerformed) toast.run?.invoke()
            }
        }
    }
    val entry by nav.currentBackStackEntryAsState()
    val inset = when (entry?.destination?.route) {
        Routes.HOME -> if (wide) 96.dp else 100.dp
        Routes.CHAT, Routes.NEW -> 96.dp
        Routes.TERMINAL, Routes.SUBAGENT -> 72.dp
        Routes.WELCOME -> 120.dp
        else -> 16.dp
    }
    SnackbarHost(page, Modifier.align(Alignment.BottomCenter).imePadding().navigationBarsPadding().padding(bottom = inset))
}

/** Phone Home's tabs. Large screens list sessions in the sidebar instead. */
enum class HomeTab { Sessions, Inbox, Fleet }

@OptIn(ExperimentalMaterial3ExpressiveApi::class, androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun Home(
    model: AppModel,
    open: (String) -> Unit,
    selected: String? = null,
    onSettings: () -> Unit,
    onSearch: () -> Unit,
    onNew: () -> Unit,
    onArchived: () -> Unit,
    onVoice: () -> Unit,
    onVoiceSettings: () -> Unit,
    /** Phones: a bottom bar with Sessions, Inbox and Fleet. Null on the tablet sidebar. */
    tab: HomeTab? = null,
    onTab: (HomeTab) -> Unit = {},
    onOpenDevice: (uniffi.zeron_core.DeviceView) -> Unit = {},
    onNewInProject: (String) -> Unit = {},
) {
    var fabExpanded by rememberSaveable { mutableStateOf(true) }
    val fabScroll = remember {
        object : androidx.compose.ui.input.nestedscroll.NestedScrollConnection {
            override fun onPreScroll(available: androidx.compose.ui.geometry.Offset, source: androidx.compose.ui.input.nestedscroll.NestedScrollSource): androidx.compose.ui.geometry.Offset {
                if (available.y < -4f) fabExpanded = false else if (available.y > 4f) fabExpanded = true
                return androidx.compose.ui.geometry.Offset.Zero
            }
        }
    }
    val selection = rememberSelection()
    val voiceButton: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {
        if (sh.zeron.android.voice.rememberVoiceVisible(model.voice)) {
            sh.zeron.android.voice.VoiceHeaderButton(
                model.voice,
                onOpenStage = onVoice,
                onOpenSettings = onVoiceSettings,
                size = 40.dp,
                container = Color.Transparent,
            )
        }
    }
    if (tab != null && tab != HomeTab.Sessions) androidx.activity.compose.BackHandler { onTab(HomeTab.Sessions) }
    var newProject by remember { mutableStateOf(false) }
    var fleetProject by rememberSaveable { mutableStateOf<String?>(null) }
    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        Box(Modifier.fillMaxSize().nestedScroll(fabScroll)) {
            when (tab ?: HomeTab.Sessions) {
                HomeTab.Sessions -> SessionsScreen(
                    model,
                    onOpen = open,
                    onArchived = onArchived,
                    selected = selected,
                    onSearch = onSearch,
                    onSettings = onSettings,
                    searchActions = voiceButton,
                    onOpenInbox = if (tab != null) ({ onTab(HomeTab.Inbox) }) else null,
                    bottomPadding = if (tab != null) 112.dp else 96.dp,
                    selection = selection,
                )
                HomeTab.Inbox -> InboxScreen(model, onOpen = open)
                HomeTab.Fleet -> FleetScreen(
                    model,
                    onOpenDevice = onOpenDevice,
                    onOpenProject = { p -> fleetProject = p.key },
                    onNewProject = { newProject = true },
                )
            }
        }
        if (tab == null) {
            ExtendedFloatingActionButton(
                text = { Text("New session") },
                icon = { ZIcon(ZIcons.NewSession, null, Modifier.size(24.dp)) },
                onClick = onNew,
                expanded = fabExpanded,
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .navigationBarsPadding()
                    .padding(16.dp),
            )
        } else {
            androidx.compose.animation.AnimatedVisibility(
                visible = !selection.active,
                enter = androidx.compose.animation.slideInVertically { it } + androidx.compose.animation.fadeIn(),
                exit = androidx.compose.animation.slideOutVertically { it } + androidx.compose.animation.fadeOut(),
                modifier = Modifier.align(Alignment.BottomCenter),
            ) {
                HomeBar(model, tab, onTab, onNew)
            }
        }
    }
    fleetProject?.let { key ->
        ProjectSheet(
            model,
            key,
            onDismiss = { fleetProject = null },
            onNewSession = { id ->
                fleetProject = null
                onNewInProject(id)
            },
        )
    }
    if (newProject) {
        NewProjectScreen(model, onDismiss = { newProject = false }) { id ->
            newProject = false
            onNewInProject(id)
        }
    }
}

/** Sessions, Inbox (with how many chats need you) and Fleet, beside the New session button. */
@Composable
private fun HomeBar(model: AppModel, tab: HomeTab, onTab: (HomeTab) -> Unit, onNew: () -> Unit) {
    val workspace by model.workspace.collectAsState()
    val heldSeen by model.heldSeenIds.collectAsState()
    val needsYou = remember(workspace, heldSeen) { inboxBuckets(workspace, heldSeen).needsYou.size }
    FloatingNavBar(
        listOf(
            NavItem("Sessions", ZIcons.SideChats, tab == HomeTab.Sessions) { onTab(HomeTab.Sessions) },
            NavItem("Inbox", ZIcons.Inbox, tab == HomeTab.Inbox, badge = needsYou) { onTab(HomeTab.Inbox) },
            NavItem("Fleet", ZIcons.Fleet, tab == HomeTab.Fleet) { onTab(HomeTab.Fleet) },
        ),
        Modifier.navigationBarsPadding().padding(bottom = 12.dp),
        trailing = {
            androidx.compose.material3.FloatingActionButton(
                onClick = onNew,
                containerColor = MaterialTheme.colorScheme.primary,
                contentColor = MaterialTheme.colorScheme.onPrimary,
                shape = androidx.compose.foundation.shape.RoundedCornerShape(22.dp),
                modifier = Modifier.size(64.dp).semantics { contentDescription = "New session" },
            ) { ZIcon(ZIcons.NewSession, null, Modifier.size(26.dp)) }
        },
    )
}

@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun Tip(text: String, content: @Composable () -> Unit) {
    TooltipBox(
        positionProvider = TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Above),
        tooltip = { PlainTooltip { Text(text) } },
        state = rememberTooltipState(),
        content = content,
    )
}
