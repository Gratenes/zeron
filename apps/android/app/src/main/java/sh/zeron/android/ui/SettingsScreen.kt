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

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SettingsScreen(
    model: AppModel,
    onArchived: () -> Unit,
    onOpenVoiceSettings: () -> Unit = {},
    onOpenPhoneAccess: () -> Unit = {},
    onBack: (() -> Unit)? = null,
    onOpenProviders: () -> Unit = {},
    onOpenCloud: () -> Unit = {},
    onOpenBilling: () -> Unit = {},
    /** Phones: Devices and Projects open Home's Fleet tab. */
    onOpenFleet: (() -> Unit)? = null,
) {
    val appearance by model.appearance.collectAsState()
    val groupByProject by model.groupByProject.collectAsState()
    var confirmSignOut by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    val workspace by model.workspace.collectAsState()
    val devices = workspace?.devices.orEmpty()
    val list = androidx.compose.foundation.lazy.rememberLazyListState()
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
        section("Agents")
        item {
            val cloud = model.cloud
            LaunchedEffect(Unit) { cloud.refresh() }
            val offered = model.cloudOffered
            val count = if (offered) 4 else 2
            val hosts = devices.filter { it.isExecutionHost }
            val client by model.client.collectAsState()
            val online = hosts.filter { it.online }.map { it.id }
            // The computers' cached lists (no provider probe): what the accounts pages last read.
            LaunchedEffect(client, online) {
                val c = client ?: return@LaunchedEffect
                for (id in online) {
                    if (DeviceAccountsCache.get(c, id) == null) runCatching { DeviceAccountsCache.load(c, id, force = false) }
                }
            }
            val usage = client?.let { c -> usageSummary(online.mapNotNull { DeviceAccountsCache.get(c, it) }) }
            val where = if (hosts.isEmpty()) "Agents and their accounts on each device" else "Agents and accounts on ${hosts.size} device${if (hosts.size == 1) "" else "s"}"
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                CloudRow(
                    0, count, "Providers and accounts",
                    usage?.let { "Usage: $it" } ?: where,
                    leading = { IconTile(ZIcons.Bot) }, onClick = onOpenProviders,
                )
                AccessDefaultsRow(model, 1, count)
                if (offered) {
                    CloudRow(2, count, "Cloud", cloud.problem?.title ?: cloud.githubAccount?.let { "GitHub @$it" } ?: "Connect GitHub", leading = { IconTile(ZIcons.Cloud) }, onClick = onOpenCloud)
                    val credits = cloud.credits?.let { "${sh.zeron.android.core.CloudStore.credits(it)} credits" }
                    val plan = cloud.billing?.plan?.let { "${it.name} plan" }
                    CloudRow(3, count, "Billing", listOfNotNull(plan, credits).joinToString(" · ").ifEmpty { "Plans and credits" }, leading = { IconTile(ZIcons.Wallet) }, onClick = onOpenBilling)
                }
            }
        }
        section("Workspace")
        item {
            val hosts = devices.filter { it.isExecutionHost }
            val online = hosts.count { it.online || it.isSelf }
            val projects = workspace?.let(::fleetProjects).orEmpty()
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                CloudRow(0, 5, "Devices", if (hosts.isEmpty()) "No computers yet" else "$online of ${hosts.size} online", leading = { IconTile(ZIcons.Fleet) }, onClick = onOpenFleet ?: onOpenProviders)
                CloudRow(1, 5, "Projects", "${projects.size} project${if (projects.size == 1) "" else "s"}", leading = { IconTile(ZIcons.Folder) }, onClick = onOpenFleet ?: onOpenProviders)
                SegmentedListItem(
                    onClick = { model.setGroupByProject(!groupByProject) },
                    shapes = segmentedShapes(2, 5),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Project) },
                    supportingContent = { Text("Recent sessions grouped by repository") },
                    trailingContent = { Switch(groupByProject, { model.setGroupByProject(it) }) },
                ) { Text("Group by project") }
                ArchiveIdleRow(model, 3, 5)
                SegmentedListItem(
                    onClick = onArchived,
                    shapes = segmentedShapes(4, 5),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Archive) },
                    supportingContent = { (workspace?.archived?.size ?: 0).takeIf { it > 0 }?.let { Text("$it sessions") } },
                    trailingContent = { ZIcon(ZIcons.ChevronRight, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.outline) },
                ) { Text("Archived sessions") }
            }
        }
        section("This phone")
        item {
            val voiceShown = sh.zeron.android.voice.rememberVoiceVisible(model.voice)
            val count = if (voiceShown) 3 else 2
            val hide = sh.zeron.android.core.UiPrefs.hideEmails
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                if (voiceShown) {
                    val style by model.voice.selectedStyle.collectAsState()
                    SegmentedListItem(
                        onClick = onOpenVoiceSettings,
                        shapes = segmentedShapes(0, count),
                        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                        leadingContent = { IconTile(sh.zeron.android.R.drawable.zi_microphone) },
                        supportingContent = {
                            Text(style?.let { "Codex voice · ${sh.zeron.android.voice.VoiceController.styleLabel(it)}" } ?: "Codex voice device and style")
                        },
                    ) { Text("Voice") }
                }
                SegmentedListItem(
                    onClick = onOpenPhoneAccess,
                    shapes = segmentedShapes(count - 2, count),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(sh.zeron.android.R.drawable.zi_smartphone) },
                    supportingContent = { Text("What agents may do on this phone: screen, texts, apps") },
                ) { Text("Agent phone access") }
                SegmentedListItem(
                    onClick = { sh.zeron.android.core.UiPrefs.hideEmails = !hide },
                    shapes = segmentedShapes(count - 1, count),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.EyeClosed) },
                    supportingContent = { Text("Shows addresses as j•••@example.com, for screenshots and screen sharing") },
                    trailingContent = { Switch(hide, { sh.zeron.android.core.UiPrefs.hideEmails = it }) },
                ) { Text("Hide email addresses") }
            }
        }
        section("Chat")
        item {
            val browser = sh.zeron.android.core.UiPrefs.linksInBrowser
            val enter = sh.zeron.android.core.UiPrefs.enterSends
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                SegmentedListItem(
                    onClick = { sh.zeron.android.core.UiPrefs.linksInBrowser = !browser },
                    shapes = segmentedShapes(0, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Link) },
                    supportingContent = { Text(if (browser) "Links in chats open in your browser app" else "Links in chats open in a tab inside Zeron") },
                    trailingContent = { Switch(browser, { sh.zeron.android.core.UiPrefs.linksInBrowser = it }) },
                ) { Text("Open links in browser app") }
                SegmentedListItem(
                    onClick = { sh.zeron.android.core.UiPrefs.enterSends = !enter },
                    shapes = segmentedShapes(1, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Keyboard) },
                    supportingContent = { Text(if (enter) "On a keyboard, Enter sends and Shift+Enter adds a line" else "On a keyboard, Ctrl+Enter sends") },
                    trailingContent = { Switch(enter, { sh.zeron.android.core.UiPrefs.enterSends = it }) },
                ) { Text("Enter sends") }
            }
        }
        section("Android Auto")
        item {
            val pausesMusic by model.carPausesMusic.collectAsState()
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                SegmentedListItem(
                    onClick = { model.setCarPausesMusic(!pausesMusic) },
                    shapes = segmentedShapes(0, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Speaker) },
                    supportingContent = { Text("Louder: the voice plays at music volume instead of navigation-voice volume") },
                    trailingContent = { Switch(pausesMusic, { model.setCarPausesMusic(it) }) },
                ) { Text("Pause music while Zeron talks") }
                CarNotificationsRow()
            }
        }
        item { CarDictationSettings(model) }
        section("Appearance")
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                Surface(shape = segmentedShapes(0, 2).shape, color = cardColor()) {
                    Column(Modifier.padding(16.dp)) {
                        Text("Theme", style = MaterialTheme.typography.titleMedium)
                        Spacer(Modifier.height(12.dp))
                        Row(horizontalArrangement = Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
                            val modes = listOf(
                                Triple(ThemeMode.System, "System", ZIcons.Monitor),
                                Triple(ThemeMode.Light, "Light", ZIcons.Sun),
                                Triple(ThemeMode.Dark, "Dark", ZIcons.Moon),
                            )
                            modes.forEachIndexed { index, (mode, label, icon) ->
                                ToggleButton(
                                    checked = appearance.mode == mode,
                                    onCheckedChange = { model.setAppearance(appearance.copy(mode = mode)) },
                                    modifier = Modifier.weight(1f).semantics { role = Role.RadioButton },
                                    shapes = when (index) {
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
                SegmentedListItem(
                    onClick = { model.setAppearance(appearance.copy(dynamicColor = !appearance.dynamicColor)) },
                    shapes = segmentedShapes(1, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Magic) },
                    supportingContent = { Text("Tint Zeron with your wallpaper's palette") },
                    trailingContent = { Switch(appearance.dynamicColor, { model.setAppearance(appearance.copy(dynamicColor = it)) }) },
                ) { Text("Wallpaper colors") }
            }
        }
        section("Wallpaper")
        item { WallpaperSettings(model) }
        section("About")
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
                val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
                val context = androidx.compose.ui.platform.LocalContext.current
                val app = androidx.compose.runtime.remember { runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull().orEmpty() }
                SegmentedListItem(
                    onClick = {
                        clipboard.setText(androidx.compose.ui.text.AnnotatedString("Zeron for Android $app · core ${coreVersion()}"))
                        model.toast("Version copied")
                    },
                    shapes = segmentedShapes(0, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Info) },
                    supportingContent = { Text("Zeron for Android $app · core ${coreVersion()} · tap to copy") },
                ) { Text("Version") }
                SegmentedListItem(
                    onClick = { if (model.isDemo) model.signOut() else confirmSignOut = true },
                    shapes = segmentedShapes(1, 2),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { IconTile(ZIcons.Logout, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer) },
                ) { Text(if (model.isDemo) "Leave demo" else "Sign out", color = MaterialTheme.colorScheme.error) }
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
private fun CarNotificationsRow() {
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
        shapes = segmentedShapes(1, 2),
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
