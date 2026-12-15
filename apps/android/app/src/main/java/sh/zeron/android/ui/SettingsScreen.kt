package sh.zeron.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import sh.zeron.android.car.ModelState
import sh.zeron.android.core.AppModel
import sh.zeron.android.design.ThemeMode
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.coreVersion
import kotlinx.coroutines.launch

/**
 * One row of Settings, findable by search: drawn in its section's group, or —
 * `standalone` — as its own group (it pads and shapes itself).
 */
private class Setting(
    val section: String,
    val title: String,
    val keywords: String = "",
    val standalone: Boolean = false,
    val row: @Composable (index: Int, count: Int) -> Unit,
)

/** Whether every word of `query` appears in `text` (any case); a blank query matches nothing. */
internal fun settingMatches(query: String, text: String): Boolean {
    val words = query.trim().lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }
    if (words.isEmpty()) return false
    val hay = text.lowercase()
    return words.all { it in hay }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SettingsScreen(
    model: AppModel,
    onArchived: () -> Unit,
    onOpenVoiceSettings: () -> Unit = {},
    onOpenPhoneAccess: () -> Unit = {},
    onBack: (() -> Unit)? = null,
    onOpenProviders: () -> Unit = {},
    onOpenMcpServers: () -> Unit = {},
    onOpenCloud: () -> Unit = {},
    onOpenBilling: () -> Unit = {},
    /** Phones: Devices and Projects open Home's Fleet tab. */
    onOpenFleet: (() -> Unit)? = null,
) {
    val appearance by model.appearance.collectAsState()
    val groupByProject by model.groupByProject.collectAsState()
    var confirmSignOut by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    var query by androidx.compose.runtime.saveable.rememberSaveable { androidx.compose.runtime.mutableStateOf("") }
    val workspace by model.workspace.collectAsState()
    val client by model.client.collectAsState()
    val devices = workspace?.devices.orEmpty()
    val hosts = devices.filter { it.isExecutionHost }
    val online = hosts.filter { it.online }.map { it.id }
    val cloud = model.cloud
    val offered = model.cloudOffered
    val voiceShown = sh.zeron.android.voice.rememberVoiceVisible(model.voice)
    val prefs = sh.zeron.android.core.UiPrefs
    LaunchedEffect(Unit) { cloud.refresh() }
    // The computers' cached lists (no provider probe): what the accounts pages last read.
    LaunchedEffect(client, online) {
        val c = client ?: return@LaunchedEffect
        for (id in online) {
            if (DeviceAccountsCache.get(c, id) == null) runCatching { DeviceAccountsCache.load(c, id, force = false) }
        }
    }
    val list = androidx.compose.foundation.lazy.rememberLazyListState()

    val settings = buildList {
        add(Setting("Agents", "Providers and accounts", "agents accounts logins sign in usage limits plan rotation claude codex api keys harnesses") { i, n ->
            val usage = client?.let { c -> usageSummary(online.mapNotNull { DeviceAccountsCache.get(c, it) }) }
            val where = if (hosts.isEmpty()) "Agents and their accounts on each device" else "Agents and accounts on ${hosts.size} device${if (hosts.size == 1) "" else "s"}"
            CloudRow(i, n, "Providers and accounts", usage?.let { "Usage: $it" } ?: where, leading = { IconTile(ZIcons.Bot) }, onClick = onOpenProviders)
        })
        add(Setting("Agents", "MCP servers", "mcp servers tools connectors integrations linear github sentry") { i, n ->
            CloudRow(i, n, "MCP servers", "Tools your agents can reach on each computer", leading = { IconTile(ZIcons.Server) }, onClick = onOpenMcpServers)
        })
        add(Setting("Agents", "Access defaults", "permissions approvals plan first mode sandbox new sessions") { i, n -> AccessDefaultsRow(model, i, n) })
        if (offered) {
            add(Setting("Agents", "Cloud", "github cloud machines repositories") { i, n ->
                CloudRow(i, n, "Cloud", cloud.problem?.title ?: cloud.githubAccount?.let { "GitHub @$it" } ?: "Connect GitHub", leading = { IconTile(ZIcons.Cloud) }, onClick = onOpenCloud)
            })
            add(Setting("Agents", "Billing", "plan credits subscription payment pricing") { i, n ->
                val credits = cloud.credits?.let { "${sh.zeron.android.core.CloudStore.credits(it)} credits" }
                val plan = cloud.billing?.plan?.let { "${it.name} plan" }
                CloudRow(i, n, "Billing", listOfNotNull(plan, credits).joinToString(" · ").ifEmpty { "Plans and credits" }, leading = { IconTile(ZIcons.Wallet) }, onClick = onOpenBilling)
            })
        }
        add(Setting("Workspace", "Devices", "computers machines fleet online offline") { i, n ->
            val up = hosts.count { it.online || it.isSelf }
            CloudRow(i, n, "Devices", if (hosts.isEmpty()) "No computers yet" else "$up of ${hosts.size} online", leading = { IconTile(ZIcons.Fleet) }, onClick = onOpenFleet ?: onOpenProviders)
        })
        add(Setting("Workspace", "Projects", "repositories repos folders") { i, n ->
            val projects = workspace?.let(::fleetProjects).orEmpty()
            CloudRow(i, n, "Projects", "${projects.size} project${if (projects.size == 1) "" else "s"}", leading = { IconTile(ZIcons.Folder) }, onClick = onOpenFleet ?: onOpenProviders)
        })
        add(Setting("Workspace", "Group by project", "sessions list repository home") { i, n ->
            SwitchRow(i, n, "Group by project", "Recent sessions grouped by repository", ZIcons.Project, groupByProject) { model.setGroupByProject(it) }
        })
        add(Setting("Workspace", "Archive idle sessions", "auto archive cleanup old inactive sessions activity days") { i, n -> ArchiveIdleRow(model, i, n) })
        add(Setting("Workspace", "Archived sessions", "archive restore unarchive delete") { i, n ->
            CloudRow(i, n, "Archived sessions", (workspace?.archived?.size ?: 0).takeIf { it > 0 }?.let { "$it sessions" }, leading = { IconTile(ZIcons.Archive) }, onClick = onArchived)
        })
        if (voiceShown) {
            add(Setting("This phone", "Voice", "codex voice realtime speech talk style") { i, n ->
                val style by model.voice.selectedStyle.collectAsState()
                CloudRow(
                    i, n, "Voice",
                    style?.let { "Codex voice · ${sh.zeron.android.voice.VoiceController.styleLabel(it)}" } ?: "Codex voice device and style",
                    leading = { IconTile(sh.zeron.android.R.drawable.zi_microphone) }, onClick = onOpenVoiceSettings,
                )
            })
        }
        add(Setting("This phone", "Agent phone access", "permissions screen sms texts apps accessibility control") { i, n ->
            CloudRow(i, n, "Agent phone access", "What agents may do on this phone: screen, texts, apps", leading = { IconTile(sh.zeron.android.R.drawable.zi_smartphone) }, onClick = onOpenPhoneAccess)
        })
        add(Setting("This phone", "Hide email addresses", "privacy screenshots screen sharing mask") { i, n ->
            SwitchRow(i, n, "Hide email addresses", "Shows addresses as j•••@example.com, for screenshots and screen sharing", ZIcons.EyeClosed, prefs.hideEmails) { prefs.hideEmails = it }
        })
        add(Setting("Chat", "Open links in browser app", "links urls chrome custom tabs") { i, n ->
            SwitchRow(
                i, n, "Open links in browser app",
                if (prefs.linksInBrowser) "Links in chats open in your browser app" else "Links in chats open in a tab inside Zeron",
                ZIcons.Link, prefs.linksInBrowser,
            ) { prefs.linksInBrowser = it }
        })
        add(Setting("Chat", "Enter sends", "keyboard shortcut ctrl enter newline hardware send") { i, n ->
            SwitchRow(
                i, n, "Enter sends",
                if (prefs.enterSends) "On a keyboard, Enter sends and Shift+Enter adds a line" else "On a keyboard, Ctrl+Enter sends",
                ZIcons.Keyboard, prefs.enterSends,
            ) { prefs.enterSends = it }
        })
        add(Setting("Chat", "Text size", "font size zoom bigger smaller larger accessibility") { i, n -> TextSizeRow(i, n) })
        add(Setting("Chat", "Math", "latex tex katex formulas equations font typeset") { i, n -> MathRow(i, n) })
        add(Setting("Android Auto", "Pause music while Zeron talks", "car audio volume music") { i, n ->
            val pausesMusic by model.carPausesMusic.collectAsState()
            SwitchRow(i, n, "Pause music while Zeron talks", "Louder: the voice plays at music volume instead of navigation-voice volume", ZIcons.Speaker, pausesMusic) { model.setCarPausesMusic(it) }
        })
        add(Setting("Android Auto", "Agent reports in the car", "notifications car alerts read out") { i, n -> CarNotificationsRow(i, n) })
        add(Setting("Android Auto", "Dictation", "car dictation parakeet speech recognition offline model microphone", standalone = true) { _, _ -> CarDictationSettings(model) })
        add(Setting("Appearance", "Theme", "dark light mode night system appearance") { i, n -> ThemeRow(model, i, n) })
        add(Setting("Appearance", "Wallpaper colors", "dynamic color material you palette tint") { i, n ->
            SwitchRow(i, n, "Wallpaper colors", "Tint Zeron with your wallpaper's palette", ZIcons.Magic, appearance.dynamicColor) {
                model.setAppearance(appearance.copy(dynamicColor = it))
            }
        })
        add(Setting("Wallpaper", "Wallpaper", "background photo image picture effect blur", standalone = true) { _, _ -> WallpaperSettings(model) })
        add(Setting("About", "Version", "about build copy core update") { i, n -> VersionRow(model, i, n) })
        add(Setting("About", if (model.isDemo) "Leave demo" else "Sign out", "sign out log out logout leave account demo") { i, n ->
            SegmentedListItem(
                onClick = { if (model.isDemo) model.signOut() else confirmSignOut = true },
                shapes = segmentedShapes(i, n),
                colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                leadingContent = { IconTile(ZIcons.Logout, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer) },
            ) { Text(if (model.isDemo) "Leave demo" else "Sign out", color = MaterialTheme.colorScheme.error) }
        })
    }
    val searching = query.isNotBlank()
    val shown = if (searching) settings.filter { settingMatches(query, "${it.title} ${it.section} ${it.keywords}") } else settings

    Box(Modifier.fillMaxSize()) {
    LazyColumn(
        Modifier.fillMaxSize(),
        state = list,
        contentPadding = PaddingValues(top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 8.dp, bottom = 48.dp),
    ) {
        if (onBack != null) {
            item {
                Box(Modifier.padding(start = 12.dp, top = 4.dp)) {
                    TonalCircleButton(sh.zeron.android.design.ZIcons.Back, "Back", onClick = onBack, container = MaterialTheme.colorScheme.surfaceContainerHighest)
                }
            }
        }
        item { ScreenHeader("Settings", null) }
        item("search") {
            PickerSearchBar(query, { query = it }, "Search settings", Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
        }
        if (!searching) {
            item {
                Surface(
                    shape = RoundedCornerShape(32.dp),
                    color = MaterialTheme.colorScheme.primaryContainer,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                ) {
                    Row(Modifier.padding(20.dp), verticalAlignment = Alignment.CenterVertically) {
                        Box(
                            Modifier.size(64.dp).clip(MaterialShapes.Cookie9Sided.toShape()).background(MaterialTheme.colorScheme.primary),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(model.accountName.take(1).uppercase(), style = MaterialTheme.typography.headlineSmallEmphasized, color = MaterialTheme.colorScheme.onPrimary)
                        }
                        Spacer(Modifier.width(16.dp))
                        Column {
                            Text(model.accountName, style = MaterialTheme.typography.titleLargeEmphasized, color = MaterialTheme.colorScheme.onPrimaryContainer)
                            Text(model.accountDetail, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.8f))
                        }
                    }
                }
            }
        } else if (shown.isEmpty()) {
            item {
                Text(
                    "No settings match “${query.trim()}”",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 28.dp, vertical = 24.dp),
                )
            }
        }
        for ((title, rows) in shown.groupBy { it.section }) {
            section(title)
            // Runs of grouped rows share one card stack; a standalone setting draws its own.
            val runs = mutableListOf<List<Setting>>()
            for (s in rows) {
                if (s.standalone || runs.lastOrNull()?.first()?.standalone != false) runs += listOf(s) else runs[runs.lastIndex] = runs.last() + s
            }
            for (run in runs) {
                item {
                    if (run.first().standalone) {
                        run.first().row(0, 1)
                    } else {
                        Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                            run.forEachIndexed { i, s -> s.row(i, run.size) }
                        }
                    }
                }
            }
        }
    }
    StatusBarScrim(list)
    }
    if (confirmSignOut) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirmSignOut = false },
            icon = { ZIcon(ZIcons.Logout, null) },
            title = { Text("Sign out?") },
            text = { Text("Local drafts stay on this device.") },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = {
                    confirmSignOut = false
                    model.signOut()
                }) { Text("Sign out", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { androidx.compose.material3.TextButton(onClick = { confirmSignOut = false }) { Text("Cancel") } },
        )
    }
}

/** A setting that's on or off: the whole row toggles it. */
@Composable
private fun SwitchRow(index: Int, count: Int, title: String, detail: String, icon: Int, checked: Boolean, onChange: (Boolean) -> Unit) {
    SegmentedListItem(
        onClick = { onChange(!checked) },
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        leadingContent = { IconTile(icon) },
        supportingContent = { Text(detail) },
        trailingContent = { Switch(checked, onChange) },
    ) { Text(title) }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ThemeRow(model: AppModel, index: Int, count: Int) {
    val appearance by model.appearance.collectAsState()
    Surface(shape = segmentedShapes(index, count).shape, color = cardColor()) {
        Column(Modifier.padding(16.dp)) {
            Text("Theme", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(12.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
                val modes = listOf(
                    Triple(ThemeMode.System, "System", ZIcons.Monitor),
                    Triple(ThemeMode.Light, "Light", ZIcons.Sun),
                    Triple(ThemeMode.Dark, "Dark", ZIcons.Moon),
                )
                modes.forEachIndexed { i, (mode, label, icon) ->
                    ToggleButton(
                        checked = appearance.mode == mode,
                        onCheckedChange = { model.setAppearance(appearance.copy(mode = mode)) },
                        modifier = Modifier.weight(1f).semantics { role = Role.RadioButton },
                        shapes = when (i) {
                            0 -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                            modes.lastIndex -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                            else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
                        },
                    ) {
                        ZIcon(icon, null, Modifier.size(ToggleButtonDefaults.IconSize))
                        Spacer(Modifier.size(ToggleButtonDefaults.IconSpacing))
                        Text(label)
                    }
                }
            }
        }
    }
}

@Composable
private fun VersionRow(model: AppModel, index: Int, count: Int) {
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
    val context = androidx.compose.ui.platform.LocalContext.current
    val app = androidx.compose.runtime.remember { runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull().orEmpty() }
    CloudRow(
        index, count, "Version", "Zeron for Android $app · core ${coreVersion()} · tap to copy",
        leading = { IconTile(ZIcons.Info) },
        trailing = {},
        onClick = {
            clipboard.setText(androidx.compose.ui.text.AnnotatedString("Zeron for Android $app · core ${coreVersion()}"))
            model.toast("Version copied")
        },
    )
}

private fun LazyListScope.section(title: String) {
    item {
        Text(
            title,
            style = MaterialTheme.typography.titleSmallEmphasized,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.padding(start = 28.dp, top = 24.dp, bottom = 8.dp),
        )
    }
}

@Composable
fun IconTile(
    icon: Int,
    container: Color = MaterialTheme.colorScheme.secondaryContainer,
    content: Color = MaterialTheme.colorScheme.onSecondaryContainer,
) {
    Box(Modifier.size(40.dp).clip(RoundedCornerShape(14.dp)).background(container), contentAlignment = Alignment.Center) {
        ZIcon(icon, null, Modifier.size(22.dp), tint = content)
    }
}

@Composable
private fun WallpaperSettings(model: AppModel) {
    val store = model.wallpaper
    val state by store.state.collectAsState()
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val picker = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia(),
    ) { uri -> if (uri != null) scope.launch { store.set(uri, "Photo") } }
    var effects by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    val rows = if (state.set) 3 else 1
    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
        SegmentedListItem(
            onClick = {
                picker.launch(androidx.activity.result.PickVisualMediaRequest(androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageOnly))
            },
            shapes = segmentedShapes(0, rows),
            colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
            leadingContent = { IconTile(ZIcons.Image) },
            supportingContent = { Text(if (state.set) state.name ?: "Photo" else "Shown behind new sessions and the sessions list") },
        ) { Text(if (state.set) "Change wallpaper" else "Choose wallpaper") }
        if (state.set) {
            Box {
                SegmentedListItem(
                    onClick = { effects = true },
                    shapes = segmentedShapes(1, rows),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Magic) },
                    supportingContent = { Text("${sh.zeron.android.core.WallpaperStore.label(state.effect)} — ${sh.zeron.android.core.WallpaperStore.detail(state.effect)}") },
                ) { Text("Effect") }
                ChoiceMenu(effects, { effects = false }, listOf(MenuSection("Effect", sh.zeron.android.core.WallpaperStore.effects.map { e ->
                    MenuChoice(sh.zeron.android.core.WallpaperStore.label(e), e == state.effect) { store.setEffect(e) }
                })))
            }
            SegmentedListItem(
                onClick = { store.remove() },
                shapes = segmentedShapes(2, rows),
                colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                leadingContent = { IconTile(ZIcons.Delete, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer) },
            ) { Text("Remove wallpaper", color = MaterialTheme.colorScheme.error) }
        }
    }
}


/** Android Auto dictation: the engine, and the on-device model's download. */
@Composable
private fun CarDictationSettings(model: AppModel) {
    val engine by model.carDictationEngine.collectAsState()
    val state by model.localDictation.model.state.collectAsState()
    val megabytes = { bytes: Long -> "${bytes / 1_000_000} MB" }
    Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
        SegmentedListItem(
            onClick = { model.setCarDictationEngine(sh.zeron.android.car.DictationEngine.Local) },
            shapes = segmentedShapes(0, 2),
            colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
            leadingContent = { IconTile(sh.zeron.android.R.drawable.zi_microphone) },
            supportingContent = {
                Column {
                    Text(
                        when (val s = state) {
                            ModelState.Ready -> "On this phone: live text as you talk, keeps ums and hmms. Works offline."
                            is ModelState.Downloading -> "Downloading ${megabytes(s.done)} of ${megabytes(s.total)}… Android's recognizer answers meanwhile."
                            is ModelState.Failed -> "Download failed: ${s.message}. Tap to retry."
                            ModelState.Missing -> "Downloads a ${megabytes(model.localDictation.model.totalBytes)} model once."
                        },
                    )
                    (state as? ModelState.Downloading)?.let {
                        LinearProgressIndicator(
                            progress = { it.done.toFloat() / it.total.coerceAtLeast(1) },
                            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        )
                    }
                }
            },
            trailingContent = {
                androidx.compose.material3.RadioButton(
                    selected = engine == sh.zeron.android.car.DictationEngine.Local,
                    onClick = { model.setCarDictationEngine(sh.zeron.android.car.DictationEngine.Local) },
                )
            },
        ) { Text("Dictation: Local Parakeet") }
        SegmentedListItem(
            onClick = { model.setCarDictationEngine(sh.zeron.android.car.DictationEngine.Android) },
            shapes = segmentedShapes(1, 2),
            colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
            leadingContent = { IconTile(sh.zeron.android.R.drawable.zi_microphone) },
            supportingContent = { Text("The phone's speech recognizer. Also the fallback for the local one.") },
            trailingContent = {
                androidx.compose.material3.RadioButton(
                    selected = engine == sh.zeron.android.car.DictationEngine.Android,
                    onClick = { model.setCarDictationEngine(sh.zeron.android.car.DictationEngine.Android) },
                )
            },
        ) { Text("Dictation: Android") }
        if (state == ModelState.Ready) {
            androidx.compose.material3.TextButton(onClick = { model.removeDictationModel() }) { Text("Remove downloaded model") }
        }
    }
}

/**
 * Agent reports reach the car as notifications. Onboarding no longer asks for that permission
 * (Android has no agent push yet), so it is asked for here, where it is used.
 */
@Composable
private fun CarNotificationsRow(index: Int = 1, count: Int = 2) {
    val context = androidx.compose.ui.platform.LocalContext.current
    fun granted() = android.os.Build.VERSION.SDK_INT < 33 ||
        context.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) == android.content.pm.PackageManager.PERMISSION_GRANTED
    var allowed by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(granted()) }
    val ask = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) { allowed = granted() }
    SegmentedListItem(
        onClick = {
            if (allowed) {
                runCatching {
                    context.startActivity(
                        android.content.Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                            .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, context.packageName),
                    )
                }
            } else {
                ask.launch(android.Manifest.permission.POST_NOTIFICATIONS)
            }
        },
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        leadingContent = { IconTile(ZIcons.Chat) },
        supportingContent = { Text(if (allowed) "On · agent reports are read out in the car" else "Off · allow notifications so agent reports reach the car") },
        trailingContent = { if (!allowed) androidx.compose.material3.TextButton(onClick = { ask.launch(android.Manifest.permission.POST_NOTIFICATIONS) }) { Text("Allow") } },
    ) { Text("Agent reports in the car") }
}

/** The access a new session starts with; each harness runs the nearest mode it offers. */
@Composable
private fun AccessDefaultsRow(model: AppModel, index: Int, count: Int) {
    var draft by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(model.lastDraft) }
    var open by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    val access = draft.access ?: DEFAULT_ACCESS
    Box {
        CloudRow(
            index, count, "Access defaults",
            if (draft.plan) "Plan first, then ${accessTitle(access).replaceFirstChar { it.lowercase() }}" else accessTitle(access),
            leading = { IconTile(ZIcons.Shield) },
            onClick = { open = true },
        )
        Box(Modifier.align(Alignment.BottomEnd)) {
            ChoiceMenu(open, { open = false }, listOf(
                MenuSection("New sessions", uniffi.zeron_core.AccessMode.entries.map { m ->
                    MenuChoice(accessLabel(m), m == access, accessDetail(m)) {
                        draft = model.lastDraft.copy(access = m)
                        model.lastDraft = draft
                    }
                }),
                MenuSection("Before it acts", listOf(
                    MenuChoice("Plan first", draft.plan, "Where the agent can, it writes a plan and waits for your go-ahead.") {
                        draft = model.lastDraft.copy(plan = !draft.plan)
                        model.lastDraft = draft
                    },
                )),
            ))
        }
    }
}

/** Archives sessions nobody touched for a while, like the desktop app's Activity setting. */
@Composable
private fun ArchiveIdleRow(model: AppModel, index: Int, count: Int) {
    val days by model.archiveAfterDays.collectAsState()
    var open by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    Box {
        CloudRow(
            index, count, "Archive idle sessions",
            if (days == 0) "Never" else "${sh.zeron.android.core.archiveAfterLabel(days)} without activity · pinned ones stay",
            leading = { IconTile(ZIcons.Snooze) },
            onClick = { open = true },
        )
        Box(Modifier.align(Alignment.BottomEnd)) {
            ChoiceMenu(open, { open = false }, listOf(
                MenuSection("Archive idle sessions", sh.zeron.android.core.ARCHIVE_AFTER_DAYS.map { d ->
                    MenuChoice(sh.zeron.android.core.archiveAfterLabel(d), d == days) { model.setArchiveAfterDays(d) }
                }),
            ))
        }
    }
}

/** Chat text size, on top of the system's font size. */
@Composable
private fun TextSizeRow(index: Int, count: Int) {
    val prefs = sh.zeron.android.core.UiPrefs
    var open by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    Box {
        CloudRow(
            index, count, "Text size",
            "${sh.zeron.android.core.chatTextScaleLabel(prefs.chatTextScale)} · messages and replies in chats",
            leading = { IconTile(ZIcons.TextSize) },
            onClick = { open = true },
        )
        Box(Modifier.align(Alignment.BottomEnd)) {
            ChoiceMenu(open, { open = false }, listOf(
                MenuSection("Text size in chats", sh.zeron.android.core.CHAT_TEXT_SCALES.map { s ->
                    MenuChoice(sh.zeron.android.core.chatTextScaleLabel(s), s == prefs.chatTextScale) { prefs.chatTextScale = s }
                }),
            ))
        }
    }
}

/** How chats typeset math: on or TeX source, the font, the size (iOS's Math settings). */
@Composable
private fun MathRow(index: Int, count: Int) {
    val prefs = sh.zeron.android.core.UiPrefs
    var open by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    Box {
        CloudRow(
            index, count, "Math",
            if (prefs.mathRender) "${sh.zeron.android.core.mathFaceLabel(prefs.mathFace)} · ${prefs.mathSize}%" else "Shown as TeX source",
            leading = { IconTile(ZIcons.Sigma) },
            onClick = { open = true },
        )
        Box(Modifier.align(Alignment.BottomEnd)) {
            ChoiceMenu(open, { open = false }, searchable = false, sections = listOfNotNull(
                MenuSection("Math in chats", listOf(
                    MenuChoice("Typeset", prefs.mathRender, "Formulas like \\frac{a}{b} drawn as math") { prefs.mathRender = true },
                    MenuChoice("TeX source", !prefs.mathRender, "The formula as the agent wrote it") { prefs.mathRender = false },
                )),
                if (prefs.mathRender) MenuSection("Font", sh.zeron.android.core.MATH_FACES.map { f ->
                    MenuChoice(sh.zeron.android.core.mathFaceLabel(f), f == prefs.mathFace, sh.zeron.android.core.mathFaceDetail(f)) { prefs.mathFace = f }
                }) else null,
                if (prefs.mathRender) MenuSection("Size", sh.zeron.android.core.MATH_SIZES.map { p ->
                    MenuChoice("$p%", p == prefs.mathSize) { prefs.mathSize = p }
                }) else null,
            ))
        }
    }
}
