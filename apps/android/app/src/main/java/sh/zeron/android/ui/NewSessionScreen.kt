package sh.zeron.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.background
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.launch
import sh.zeron.android.core.AppModel
import sh.zeron.android.core.inProject
import sh.zeron.android.design.HarnessMark
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.ModelInfo
import uniffi.zeron_core.fallbackHarnesses
import uniffi.zeron_core.fallbackModels
import uniffi.zeron_core.modelLabel
import uniffi.zeron_core.harnessLabel
import uniffi.zeron_core.reasoningLabel

private data class ModelChoice(val harness: String, val harnessLabel: String, val model: ModelInfo)

private const val CLOUD_MODELS = "\u0000cloud"

private val modelCache = HashMap<String, List<ModelChoice>>()

private fun catalogModels(): List<ModelChoice> = fallbackHarnesses().filter { it.offered }.flatMap { h ->
    fallbackModels(h.id).map { ModelChoice(h.id, h.label, it) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewSessionScreen(
    model: AppModel,
    onClose: (() -> Unit)?,
    onCreated: (String) -> Unit,
    onOpenBilling: () -> Unit = {},
    focusOnAppear: Boolean = true,
    /** The history drawer's "New session" while this page is open, with its project filter if any. */
    projectPicks: Flow<String?> = emptyFlow(),
) {
    val workspace by model.workspace.collectAsState()
    val client by model.client.collectAsState()
    var draft by remember { mutableStateOf(model.lastDraft) }
    val composer = remember { ComposerModel(model.newSessionText).apply { attachments.addAll(model.newSessionAttachments) } }
    var created by remember { mutableStateOf(false) }
    fun rememberDraft() {
        if (created) return
        model.lastDraft = draft
        model.newSessionText = composer.text
        model.newSessionAttachments = composer.attachments.toList()
    }
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    androidx.compose.runtime.DisposableEffect(lifecycle) {
        val observer = androidx.lifecycle.LifecycleEventObserver { _, event ->
            if (event == androidx.lifecycle.Lifecycle.Event.ON_STOP) rememberDraft()
        }
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            rememberDraft()
        }
    }
    var newProject by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    // "New session" from the drawer: its project, then straight back to typing.
    LaunchedEffect(projectPicks) {
        projectPicks.collect { id ->
            if (id != null) draft = draft.inProject(id, workspace?.projects)
            runCatching { focus.requestFocus() }
        }
    }
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()

    val cloud = model.cloud
    LaunchedEffect(Unit) { if (cloud.info == null) cloud.refresh() }
    val projects = workspace?.projects.orEmpty().filter { !it.isCloud || model.cloudOffered }
    val hosts = workspace?.devices.orEmpty().filter { it.isExecutionHost }
    val project = projects.firstOrNull { it.id == draft.projectId }
    val runsOnCloud = project != null && (project.isCloud || (draft.cloud && (cloud.reaches(project.githubRepo) || model.isDemo && model.cloudOffered)))
    val cloudReach = project != null && model.cloudOffered && (project.isCloud || cloud.reaches(project.githubRepo) || model.isDemo && project.githubRepo != null)
    LaunchedEffect(projects.size) {
        if (model.launch.route == "new:cloud" && !draft.cloud) {
            projects.firstOrNull { it.isCloud || it.githubRepo != null }?.let { draft = draft.copy(projectId = it.id, hostId = null, branch = null, cloud = true) }
        }
    }
    var starting by remember { mutableStateOf(false) }
    var cloudFailure by remember { mutableStateOf<String?>(null) }
    var cloudProject by remember { mutableStateOf(false) }
    LaunchedEffect(workspace) {
        if (draft.projectId == null && draft.hostId == null) {
            draft = draft.copy(projectId = (projects.firstOrNull { it.deviceOnline } ?: projects.firstOrNull())?.id)
        }
        if (draft.projectId == null && draft.hostId == null) {
            draft = draft.copy(hostId = (hosts.firstOrNull { it.online } ?: hosts.firstOrNull())?.id)
        }
    }
    val deviceId = project?.deviceId ?: draft.hostId ?: ""
    val modelsKey = if (runsOnCloud) CLOUD_MODELS else deviceId

    var harnessInfo by remember(deviceId) { mutableStateOf(HarnessCatalog.cached(deviceId).orEmpty()) }
    var models by remember(modelsKey) {
        mutableStateOf(modelCache[modelsKey] ?: catalogModels().filter { !runsOnCloud || it.harness in sh.zeron.android.core.CloudStore.harnesses })
    }
    LaunchedEffect(modelsKey, models) {
        if (runsOnCloud && models.none { it.harness == draft.harness }) models.firstOrNull()?.let { draft = draft.copy(harness = it.harness, model = null, effort = null) }
    }
    LaunchedEffect(modelsKey, client) {
        val c = client ?: return@LaunchedEffect
        if (runsOnCloud) {
            val fresh = sh.zeron.android.core.CloudStore.agents.flatMap { a ->
                runCatching { c.cloudModels(a.harness) }.getOrNull().orEmpty().map { ModelChoice(a.harness, a.name, it) }
            }
            if (fresh.isNotEmpty()) {
                modelCache[CLOUD_MODELS] = fresh
                models = fresh
            }
            return@LaunchedEffect
        }
        if (deviceId.isEmpty()) return@LaunchedEffect
        val harnesses = runCatching { c.listHarnesses(deviceId) }.getOrNull() ?: return@LaunchedEffect
        HarnessCatalog.remember(deviceId, harnesses)
        harnessInfo = harnesses
        val fresh = harnesses.filter { it.offered }.flatMap { h ->
            (runCatching { c.listModels(deviceId, h.id) }.getOrNull() ?: fallbackModels(h.id)).map { ModelChoice(h.id, h.label, it) }
        }
        if (fresh.isNotEmpty()) {
            modelCache[deviceId] = fresh
            models = fresh
        }
    }
    val choice = models.firstOrNull { it.harness == draft.harness && it.model.id == draft.model }
        ?: models.firstOrNull { it.harness == draft.harness }

    LaunchedEffect(Unit) { if (focusOnAppear) focus.requestFocus() }

    fun createOnCloud() {
        if (starting) return
        fun outOfCredits() = scope.launch {
            if (snackbar.showSnackbar(sh.zeron.android.core.CloudStore.OUT_OF_CREDITS, "Add credits") == androidx.compose.material3.SnackbarResult.ActionPerformed) onOpenBilling()
        }
        if (cloud.outOfCredits) {
            outOfCredits()
            return
        }
        starting = true
        scope.launch {
            try {
                val id = model.createCloudSession(draft.copy(model = draft.model ?: choice?.model?.id), composer.encoded(), composer.attachments.map { it.outgoing })
                created = true
                model.newSessionText = ""
                model.newSessionAttachments = emptyList()
                onCreated(id)
            } catch (e: Exception) {
                if (sh.zeron.android.core.CloudStore.isOutOfCredits(e)) outOfCredits() else cloudFailure = sh.zeron.android.core.CloudStore.message(e)
            } finally {
                starting = false
            }
        }
    }

    fun create() {
        model.lastDraft = draft
        if (runsOnCloud) return createOnCloud()
        val id = model.createSession(draft.copy(model = draft.model ?: choice?.model?.id), composer.encoded(), composer.attachments.map { it.outgoing })
        if (id != null) {
            created = true
            model.newSessionText = ""
            model.newSessionAttachments = emptyList()
            onCreated(id)
        } else {
            scope.launch { snackbar.showSnackbar("Choose a project or a host that can run it.") }
        }
    }

    var composerBounds by remember { mutableStateOf<androidx.compose.ui.geometry.Rect?>(null) }
    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
    sh.zeron.android.design.WallpaperHero(model.wallpaper, cutout = { composerBounds })
    Scaffold(
        containerColor = androidx.compose.ui.graphics.Color.Transparent,
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            TopAppBar(
                title = { Text("New session", style = MaterialTheme.typography.titleLargeEmphasized, modifier = Modifier.padding(start = 12.dp)) },
                navigationIcon = { onClose?.let { TonalCircleButton(ZIcons.Close, "Close", onClick = it, modifier = Modifier.padding(start = 8.dp), size = 44.dp) } },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = androidx.compose.ui.graphics.Color.Transparent),
            )
        },
    ) { padding ->
        Column(
            Modifier
                .padding(top = padding.calculateTopPadding())
                .fillMaxSize()
                .imePadding()
                .navigationBarsPadding(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            // Where and how: each row opens the same picker the composer chips did.
            val hasBranch = (runsOnCloud && project?.githubRepo != null) || (!runsOnCloud && project != null && project.gitDetected)
            val harnessHere = harnessInfo.firstOrNull { it.id == draft.harness }
            val accessShown = !runsOnCloud && ((harnessHere?.accessModes?.size ?: 0) > 1 || harnessHere?.supportsPlan == true)
            val rows = 3 + (if (hasBranch) 1 else 0) + (if (accessShown) 1 else 0)
            var slotIndex = 0
            fun slot() = SetupSlot(slotIndex++, rows)
            Column(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .widthIn(max = 768.dp)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(androidx.compose.material3.ListItemDefaults.SegmentedGap),
            ) {
                Text(
                    "Where and how",
                    style = MaterialTheme.typography.titleSmallEmphasized,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(start = 12.dp, top = 8.dp, bottom = 10.dp),
                )
                ProjectSetup(draft, projects, onPick = { draft = it }, onNewProject = { newProject = true }, onNewCloudProject = if (model.cloudOffered) ({ cloudProject = true }) else null, slot = slot())
                RunOnRow(draft, project, projects, hosts, workspace, runsOnCloud, cloudReach, cloud.credits, slot()) { draft = it }
                if (runsOnCloud && project?.githubRepo != null) {
                    CloudBranchSetup(model, draft, project.githubRepo!!, slot = slot()) { draft = it }
                } else if (project != null && project.gitDetected) {
                    BranchSetup(model, draft, project.deviceId, project.path, slot = slot()) { draft = it }
                }
                val efforts = choice?.model?.reasoningLevels.orEmpty()
                ModelSetup(
                    draft,
                    choice,
                    models,
                    host = if (runsOnCloud) "Cloud" else project?.deviceName ?: hosts.firstOrNull { it.id == draft.hostId }?.name ?: "This computer",
                    hostIcon = if (runsOnCloud) ZIcons.Cloud else ZIcons.Laptop,
                    openAtStart = model.launch.companion == "model-picker",
                    slot = slot(),
                    badge = if (efforts.isNotEmpty()) ({
                        val effort = draft.effort?.takeIf { it in efforts } ?: choice?.model?.defaultReasoning ?: efforts[efforts.size / 2]
                        EffortBadge(effort, efforts) { draft = draft.copy(effort = it) }
                    }) else null,
                ) { draft = it }
                if (accessShown) AccessRow(draft, harnessHere, slot()) { draft = it }
                Spacer(Modifier.size(16.dp))
            }
            androidx.compose.animation.AnimatedVisibility(starting) {
                androidx.compose.material3.Surface(shape = androidx.compose.foundation.shape.RoundedCornerShape(50), color = MaterialTheme.colorScheme.secondaryContainer, modifier = Modifier.padding(bottom = 10.dp)) {
                    androidx.compose.foundation.layout.Row(Modifier.padding(start = 10.dp, end = 18.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        androidx.compose.material3.LoadingIndicator(Modifier.size(28.dp))
                        androidx.compose.foundation.layout.Spacer(Modifier.size(8.dp))
                        Text("Starting on Cloud…", style = MaterialTheme.typography.labelLarge)
                    }
                }
            }
            MentionSuggestions(
                composer,
                search = { q ->
                    val c = client
                    if (c == null || project == null) emptyList() else c.searchFiles(project.deviceId, null, project.id, q)
                },
                modifier = Modifier.padding(horizontal = 12.dp).widthIn(max = 768.dp),
            )
            ComposerSurface(
                model = composer,
                placeholder = "Describe the task",
                action = ComposerAction.Send,
                onAction = ::create,
                alwaysCard = true,
                focusRequester = focus,
                modifier = Modifier
                    .padding(horizontal = 12.dp)
                    .padding(bottom = 8.dp)
                    .widthIn(max = 768.dp)
                    .onGloballyPositioned { composerBounds = it.boundsInRoot() },
            )
        }
    }
    if (cloudProject) {
        androidx.compose.ui.window.Dialog(
            onDismissRequest = { cloudProject = false },
            properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
        ) {
            CloudRepoPickerScreen(model, onBack = { cloudProject = false }, onCreated = { id ->
                cloudProject = false
                draft = draft.copy(projectId = id, hostId = null, branch = null, cloud = true)
            })
        }
    }
    cloudFailure?.let { message ->
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { cloudFailure = null },
            icon = { ZIcon(ZIcons.Cloud, null) },
            title = { Text("Couldn't start on Cloud") },
            text = { Text(message) },
            confirmButton = { androidx.compose.material3.TextButton(onClick = { cloudFailure = null }) { Text("OK") } },
        )
    }
    if (newProject) {
        NewProjectScreen(model, onDismiss = { newProject = false }) { id ->
            draft = draft.copy(projectId = id, hostId = null, branch = null)
        }
    }
}
}

@Composable
private fun ProjectSetup(
    draft: sh.zeron.android.core.NewSessionDraft,
    projects: List<uniffi.zeron_core.ProjectView>,
    onPick: (sh.zeron.android.core.NewSessionDraft) -> Unit,
    onNewProject: () -> Unit,
    onNewCloudProject: (() -> Unit)? = null,
    slot: SetupSlot,
) {
    var open by remember { mutableStateOf(false) }
    val project = projects.firstOrNull { it.id == draft.projectId }
    SetupRow(slot, "Project", project?.groupName ?: "No project", tile = {
        if (project != null) ProjectTile(project.groupName, project.colorIndex.toInt(), 30.dp)
        else ZIcon(ZIcons.Home, null, Modifier.size(24.dp))
    }, onClick = { open = true })
    if (open) ProjectSheet(draft, projects, onDismiss = { open = false }, onNewProject = {
        open = false
        onNewProject()
    }, onNewCloudProject = onNewCloudProject?.let { run -> { open = false; run() } }) {
        onPick(it)
        open = false
    }
}

@Composable
private fun ProjectSheet(
    draft: sh.zeron.android.core.NewSessionDraft,
    projects: List<uniffi.zeron_core.ProjectView>,
    onDismiss: () -> Unit,
    onNewProject: () -> Unit,
    onNewCloudProject: (() -> Unit)?,
    onPick: (sh.zeron.android.core.NewSessionDraft) -> Unit,
) {
    val sheet = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val picked = projects.firstOrNull { it.id == draft.projectId }
    var query by remember { mutableStateOf("") }
    var sort by rememberPickerSort("projects", ProjectSorts)
    val all = remember(projects) { projects.groupBy { it.groupKey }.values.toList() }
    val groups = remember(all, query, sort) {
        val sorted = PickerSearch.sorted(
            all,
            sort,
            name = { it.first().groupName },
            // Latest session activity in any checkout, else when it was added.
            recent = { members -> members.maxOf { p -> p.sessions.maxOfOrNull { it.lastActivityMs } ?: p.createdAtMs } },
            created = { members -> members.maxOf { it.createdAtMs } },
        )
        PickerSearch.filter(sorted, query, { it.first().groupName }) { members ->
            members.flatMap { listOf(it.name, it.deviceName, it.path, it.githubRepo) }
        }
    }
    val searching = query.isNotBlank()
    androidx.compose.material3.ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheet,
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        androidx.compose.foundation.lazy.LazyColumn(
            contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 8.dp),
            modifier = Modifier.weight(1f, fill = false),
        ) {
            item {
                Text(
                    "Project",
                    style = MaterialTheme.typography.headlineSmallEmphasized,
                    modifier = Modifier.padding(start = 24.dp, bottom = 16.dp),
                )
            }
            if (searching && groups.isEmpty()) {
                item("no-match") {
                    Text(
                        "No projects match \u201c${query.trim()}\u201d.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 24.dp, vertical = 16.dp),
                    )
                }
            }
            groups.forEachIndexed { i, members ->
                val first = members.first()
                item(first.groupKey) {
                    val hosts = members.map { it.deviceName ?: "Host" }.distinct().sortedBy { it.lowercase() }
                    ProjectRow(
                        selected = first.groupKey == picked?.groupKey,
                        index = i,
                        count = groups.size,
                        leading = { ProjectTile(first.groupName, first.colorIndex.toInt(), 40.dp) },
                        title = first.groupName,
                        supporting = hosts.joinToString(", "),
                        mono = false,
                    ) {
                        val device = picked?.deviceId ?: draft.hostId
                        val pick = members.firstOrNull { it.id == draft.projectId }
                            ?: members.firstOrNull { it.deviceId == device }
                            ?: members.firstOrNull { it.deviceOnline }
                            ?: first
                        onPick(draft.copy(projectId = pick.id, hostId = null, branch = if (pick.id == draft.projectId && !draft.cloud) draft.branch else null, cloud = pick.isCloud))
                    }
                }
            }
            // Searching lists projects only.
            if (!searching) item("none") {
                Spacer(Modifier.size(16.dp))
                ProjectRow(
                    selected = draft.projectId == null,
                    index = 0,
                    count = if (onNewCloudProject != null) 3 else 2,
                    leading = { IconTile(ZIcons.Home) },
                    title = "No project",
                    supporting = "Run in a host's home folder",
                    mono = false,
                ) { onPick(draft.copy(projectId = null, hostId = draft.hostId ?: picked?.deviceId ?: projects.firstOrNull()?.deviceId, worktree = false)) }
            }
            if (!searching) item("new") {
                ProjectRow(
                    selected = false,
                    index = 1,
                    count = if (onNewCloudProject != null) 3 else 2,
                    leading = { IconTile(ZIcons.Plus) },
                    title = "New project…",
                    supporting = "Pick a folder on one of your computers",
                    mono = false,
                    onClick = onNewProject,
                )
            }
            if (onNewCloudProject != null && !searching) {
                item("new-cloud") {
                    ProjectRow(
                        selected = false,
                        index = 2,
                        count = 3,
                        leading = { IconTile(ZIcons.Cloud) },
                        title = "New Cloud project…",
                        supporting = "A GitHub repository, run on Cloud machines",
                        mono = false,
                        onClick = onNewCloudProject,
                    )
                }
            }
        }
        PickerSearchBar(
            query,
            { query = it },
            placeholder = "Search projects",
            sort = sort,
            sorts = ProjectSorts,
            onSort = { sort = it },
            modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 16.dp),
        )
    }
}

private val ProjectSorts = listOf(PickerSort.Name, PickerSort.Recent, PickerSort.Newest)

@Composable
private fun ProjectRow(
    selected: Boolean,
    index: Int,
    count: Int,
    leading: @Composable () -> Unit,
    title: String,
    supporting: String,
    mono: Boolean,
    onClick: () -> Unit,
) {
    androidx.compose.material3.SegmentedListItem(
        onClick = onClick,
        shapes = segmentedShapes(index, count),
        colors = androidx.compose.material3.ListItemDefaults.segmentedColors(
            containerColor = if (selected) MaterialTheme.colorScheme.secondaryContainer else cardColor(),
        ),
        leadingContent = leading,
        supportingContent = {
            Text(
                supporting,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = if (mono) sh.zeron.android.design.GeistMono else null,
                maxLines = 1,
                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
            )
        },
        trailingContent = if (selected) {
            {
                Box(
                    Modifier.size(28.dp).clip(androidx.compose.foundation.shape.CircleShape).background(MaterialTheme.colorScheme.primary),
                    contentAlignment = Alignment.Center,
                ) { ZIcon(ZIcons.Check, "Selected", Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onPrimary) }
            }
        } else {
            null
        },
        modifier = Modifier.padding(horizontal = 16.dp).padding(bottom = androidx.compose.material3.ListItemDefaults.SegmentedGap),
    ) { Text(title, style = MaterialTheme.typography.titleMedium) }
}

/** Runs on: the device (or Cloud) the session will run on, picked in the Run on sheet. */
@Composable
private fun RunOnRow(
    draft: sh.zeron.android.core.NewSessionDraft,
    project: uniffi.zeron_core.ProjectView?,
    projects: List<uniffi.zeron_core.ProjectView>,
    hosts: List<uniffi.zeron_core.DeviceView>,
    workspace: uniffi.zeron_core.WorkspaceSnapshot?,
    onCloud: Boolean,
    cloudOffered: Boolean,
    credits: Double?,
    slot: SetupSlot,
    onPick: (sh.zeron.android.core.NewSessionDraft) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val running = remember(workspace) { runningByDevice(workspace?.let(::frontRows).orEmpty()) }
    val host = if (project != null) hosts.firstOrNull { it.id == project.deviceId } else hosts.firstOrNull { it.id == draft.hostId }
    val name = when {
        onCloud -> "Cloud"
        project != null -> project.deviceName ?: host?.name ?: "Device"
        else -> host?.name ?: "Choose a device"
    }
    val online = when {
        onCloud -> true
        project != null -> project.deviceOnline
        else -> host?.let { it.online || it.isSelf } == true
    }
    SetupRow(
        slot,
        "Runs on",
        name,
        tile = { ZIcon(if (onCloud) ZIcons.Cloud else host?.let(::deviceIcon) ?: ZIcons.Laptop, null, Modifier.size(24.dp)) },
        onClick = { open = true },
        detail = if (onCloud) credits?.let { c -> { Text(" · ${sh.zeron.android.core.CloudStore.credits(c)} credits", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant) } }
            else if (host != null || project != null) ({ DeviceStatusDetail(online, running[host?.id ?: project?.deviceId] ?: 0) }) else null,
    )
    if (open) {
        val (has, others) = runOnSections(project, projects, hosts, running, draft.projectId, draft.hostId, onCloud)
        val cloud = if (cloudOffered && project != null) RunOnChoice(
            "cloud", "Cloud",
            listOfNotNull(project.githubRepo?.let { "Clones $it" }, credits?.let { "${sh.zeron.android.core.CloudStore.credits(it)} credits left" }).joinToString(" · ").ifEmpty { "Its own machine" },
            ZIcons.Cloud, online = true, selected = onCloud, enabled = true,
        ) {
            onPick(draft.copy(cloud = true, branch = null, worktree = false))
            open = false
        } else null
        RunOnSheet(project, has, others, cloud, onPick = { d ->
            onPick(
                if (d.projectId != null) draft.copy(projectId = d.projectId, hostId = null, branch = if (d.projectId == draft.projectId && !onCloud) draft.branch else null, cloud = false)
                else draft.copy(hostId = d.deviceId, cloud = false),
            )
            open = false
        }, onDismiss = { open = false })
    }
}

/** Access: when the agent asks first, and whether it plans before acting. */
@Composable
private fun AccessRow(
    draft: sh.zeron.android.core.NewSessionDraft,
    harness: uniffi.zeron_core.HarnessInfo?,
    slot: SetupSlot,
    onPick: (sh.zeron.android.core.NewSessionDraft) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val modes = harness?.accessModes.orEmpty()
    val shown = honoredAccess(draft.access ?: DEFAULT_ACCESS, modes)
    Box {
        SetupRow(
            slot,
            "Access",
            if (draft.plan) "Plan first, then ${accessTitle(shown).replaceFirstChar { it.lowercase() }}" else accessTitle(shown),
            tile = { ZIcon(ZIcons.Shield, null, Modifier.size(24.dp)) },
            onClick = { open = true },
        )
        Box(Modifier.align(Alignment.BottomEnd)) {
            ChoiceMenu(open, { open = false }, listOfNotNull(
                if (modes.size > 1) MenuSection("Access", modes.map { m -> MenuChoice(accessLabel(m), m == shown, accessDetail(m)) { onPick(draft.copy(access = m)) } }) else null,
                if (harness?.supportsPlan == true) MenuSection("Before it acts", listOf(
                    MenuChoice("Plan first", draft.plan, "Writes a plan and waits for your go-ahead.") { onPick(draft.copy(plan = !draft.plan)) },
                )) else null,
            ))
        }
    }
}

@Composable
private fun CloudBranchSetup(
    model: AppModel,
    draft: sh.zeron.android.core.NewSessionDraft,
    repo: String,
    slot: SetupSlot,
    onPick: (sh.zeron.android.core.NewSessionDraft) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    var branches by remember(repo) { mutableStateOf<List<String>?>(null) }
    val client by model.client.collectAsState()
    LaunchedEffect(open, repo) {
        if (open && branches == null) branches = runCatching { client?.githubBranches(repo) }.getOrNull().orEmpty()
    }
    MenuSetupRow(
        slot,
        caption = "Branch",
        label = draft.branch?.let { "From $it" } ?: "Default branch",
        icon = ZIcons.Branch,
        onClick = { open = true },
    ) {
        ChoiceMenu(open, { open = false }, listOf(
            MenuSection(null, listOf(MenuChoice("Default branch", draft.branch == null) { onPick(draft.copy(branch = null)) })),
            MenuSection("Branch", branches.orEmpty().map { b -> MenuChoice(b, b == draft.branch) { onPick(draft.copy(branch = b)) } }),
        ))
    }
}

@Composable
private fun BranchSetup(
    model: AppModel,
    draft: sh.zeron.android.core.NewSessionDraft,
    deviceId: String,
    repoPath: String,
    slot: SetupSlot,
    onPick: (sh.zeron.android.core.NewSessionDraft) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    var refs by remember(deviceId, repoPath) { mutableStateOf<List<String>?>(null) }
    val client by model.client.collectAsState()
    LaunchedEffect(open, deviceId, repoPath) {
        if (open && refs == null) {
            refs = runCatching { client?.listRefs(deviceId, repoPath) }.getOrNull().orEmpty()
                .sortedByDescending { it.current }.map { it.name }
        }
    }
    MenuSetupRow(
        slot,
        caption = "Branch",
        label = when {
            draft.worktree -> "New worktree from ${draft.branch ?: refs?.firstOrNull() ?: "the current branch"}"
            else -> draft.branch ?: "Current branch"
        },
        icon = ZIcons.Branch,
        onClick = { open = true },
    ) {
        val branches = refs.orEmpty()
        ChoiceMenu(open, { open = false }, listOf(
            MenuSection("Checkout", listOf(
                MenuChoice("New worktree", draft.worktree, "Run isolated from the checkout") { onPick(draft.copy(worktree = !draft.worktree)) },
            )),
            MenuSection("Branch", branches.map { b ->
                MenuChoice(b, b == (draft.branch ?: branches.firstOrNull())) { onPick(draft.copy(branch = b)) }
            }),
        ))
    }
}

@Composable
private fun ModelSetup(
    draft: sh.zeron.android.core.NewSessionDraft,
    choice: ModelChoice?,
    models: List<ModelChoice>,
    host: String,
    @androidx.annotation.DrawableRes hostIcon: Int,
    openAtStart: Boolean = false,
    slot: SetupSlot,
    badge: (@Composable () -> Unit)? = null,
    onPick: (sh.zeron.android.core.NewSessionDraft) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (openAtStart) {
            kotlinx.coroutines.delay(600)
            open = true
        }
    }
    val title = choice?.model?.label ?: draft.model?.let { modelLabel(draft.harness, it) }
        ?: fallbackModels(draft.harness).firstOrNull()?.label ?: harnessLabel(draft.harness)
    val agent = choice?.harnessLabel ?: harnessLabel(draft.harness)
    SetupRow(slot, "Agent and model", if (agent == title) title else "$agent · $title", tile = { HarnessMark(draft.harness, 26.dp) }, onClick = { open = true }, badge = badge)
    if (open) {
        val order = (listOf(draft.harness) + models.map { it.harness }).distinct()
        val tabs = order.mapNotNull { h ->
            val list = models.filter { it.harness == h }
            val first = list.firstOrNull() ?: return@mapNotNull null
            val rows = list.map { ModelPickerRow(it.model.id, it.model.label, it.model.description) }
            ModelPickerTab(h, first.harnessLabel) { rows }
        }
        ModelPickerSheet(
            tabs,
            draft.harness,
            draft.model ?: choice?.model?.id,
            host = host,
            hostIcon = hostIcon,
            onPick = { harness, row ->
                onPick(draft.copy(harness = harness, model = row.id, effort = if (harness != draft.harness) null else draft.effort))
            },
            onDismiss = { open = false },
        )
    }
}

/** The model row's effort label, with its own menu. */
@Composable
private fun EffortBadge(effort: String, efforts: List<String>, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        androidx.compose.material3.Surface(
            onClick = { open = true },
            shape = androidx.compose.foundation.shape.RoundedCornerShape(10.dp),
            color = chipContainer(),
            contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
        ) {
            Text(reasoningLabel(effort), style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp))
        }
        ChoiceMenu(open, { open = false }, listOf(MenuSection("Reasoning effort", efforts.map { e ->
            MenuChoice(reasoningLabel(e), e == effort) { onPick(e) }
        })))
    }
}

/** A setup row whose picker is a menu, anchored at the row's end. */
@Composable
private fun MenuSetupRow(
    slot: SetupSlot,
    caption: String,
    label: String,
    @androidx.annotation.DrawableRes icon: Int,
    onClick: () -> Unit,
    menu: @Composable () -> Unit,
) {
    Box {
        SetupRow(slot, caption, label, tile = { ZIcon(icon, null, Modifier.size(24.dp)) }, onClick = onClick)
        Box(Modifier.align(Alignment.BottomEnd)) { menu() }
    }
}

