package sh.zeron.android.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.ui.focus.focusRequester
import sh.zeron.android.core.projectGroups
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import sh.zeron.android.core.AppModel
import sh.zeron.android.design.HarnessMark
import sh.zeron.android.design.LocalDarkTheme
import sh.zeron.android.design.ProjectColors
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.ChatIndicator
import uniffi.zeron_core.ConnectivityState
import uniffi.zeron_core.PullRequestState
import uniffi.zeron_core.SessionRow
import uniffi.zeron_core.WorkspaceSnapshot

private val SEARCH_BAR_HEIGHT = 56.dp

@Composable
private fun SessionsSearchBar(
    onSearch: () -> Unit,
    onSettings: () -> Unit,
    account: String,
    actions: @Composable RowScope.() -> Unit,
    menu: @Composable (open: Boolean, dismiss: () -> Unit) -> Unit,
    modifier: Modifier = Modifier,
) {
    var open by remember { mutableStateOf(false) }
    Surface(
        onClick = onSearch,
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = modifier
            .statusBarsPadding()
            .padding(start = 16.dp, end = 16.dp, top = 8.dp)
            .fillMaxWidth()
            .height(SEARCH_BAR_HEIGHT)
            .semantics { contentDescription = "Search sessions" },
    ) {
        Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                ZIcon(ZIcons.Search, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text(
                "Search sessions",
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                modifier = Modifier.weight(1f).padding(start = 4.dp),
            )
            actions()
            Box {
                IconButton(onClick = { open = true }) { ZIcon(ZIcons.Tune, "List options", Modifier.size(22.dp)) }
                menu(open) { open = false }
            }
            Box(
                Modifier
                    .padding(start = 4.dp, end = 8.dp)
                    .size(32.dp)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.primary)
                    .clickable(onClickLabel = "Settings", onClick = onSettings)
                    .semantics { contentDescription = "Settings, $account" },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    account.trim().take(1).uppercase().ifEmpty { "Z" },
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.onPrimary,
                )
            }
        }
    }
}

internal enum class Filter(val label: String) { All("All"), NeedsYou("Needs you"), Working("Working"), Pinned("Pinned") }

fun liveSummary(ws: WorkspaceSnapshot): String? {
    val (working, awaiting) = liveCounts(ws)
    val parts = listOfNotNull(
        if (working > 0) "$working working" else null,
        if (awaiting > 0) "$awaiting need${if (awaiting == 1) "s" else ""} you" else null,
    )
    return parts.joinToString(" · ").ifEmpty { null }
}

internal fun frontRows(ws: WorkspaceSnapshot): List<SessionRow> {
    val seen = HashSet<String>()
    return (ws.front.pinned + ws.front.sections.flatMap { it.sessions } + ws.front.recent).filter { seen.add(it.id) }
}

private fun liveCounts(ws: WorkspaceSnapshot): Pair<Int, Int> {
    val rows = frontRows(ws)
    return rows.count { it.indicator == ChatIndicator.WORKING || it.indicator == ChatIndicator.WAITING } to rows.count { it.indicator == ChatIndicator.AWAITING_INPUT }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SessionsScreen(
    model: AppModel,
    onOpen: (String) -> Unit,
    onArchived: () -> Unit,
    selected: String? = null,
    onSearch: () -> Unit = {},
    onSettings: () -> Unit = {},
    searchActions: @Composable RowScope.() -> Unit = {},
    /** Phones: Home sits over the bottom bar; the Inbox it links to from the approval card. */
    onOpenInbox: (() -> Unit)? = null,
    bottomPadding: androidx.compose.ui.unit.Dp = 112.dp,
    /** Hoisted so Home can hide its bottom bar while rows are selected. */
    selection: SelectionState = rememberSelection(),
) {
    val workspace by model.workspace.collectAsState()
    val connectivity by model.connectivity.collectAsState()
    val groupByProject by model.groupByProject.collectAsState()
    val collapsedGroups by model.collapsed.collectAsState()
    var filter by rememberSaveable { mutableStateOf(Filter.All) }
    val scope = rememberCoroutineScope()
    var newSection by remember { mutableStateOf<String?>(null) }
    var renameSection by remember { mutableStateOf<uniffi.zeron_core.SectionView?>(null) }
    var reorder by remember { mutableStateOf(false) }
    var refreshing by remember { mutableStateOf(false) }
    val pull = rememberPullToRefreshState()
    val ws = workspace
    val counts = remember(ws) { ws?.let { liveCounts(it) } ?: (0 to 0) }
    // Groups showing every row, not just the first [GROUP_PREVIEW].
    var expanded by rememberSaveable { mutableStateOf(listOf<String>()) }
    fun expander(id: String): (Boolean) -> Unit = { open -> expanded = if (open) expanded + id else expanded - id }

    val subtitle = when {
        connectivity?.state == ConnectivityState.OFFLINE -> "Offline"
        connectivity?.state == ConnectivityState.RECONNECTING -> "Reconnecting…"
        model.isDemo -> "Demo workspace"
        else -> null
    }

    // Keyed on (id, name) only: the sections carry their rows, which change with every snapshot.
    val userSections = ws?.front?.sections.orEmpty().map { it.id to it.name }
    val delete = rememberSessionDelete(model)
    val client by model.client.collectAsState()
    val manyDevices = remember(ws) { (ws?.devices?.count { it.isExecutionHost } ?: 0) > 1 }
    val listed = remember(ws) { ws?.let { frontRows(it).map { r -> r.id }.toSet() }.orEmpty() }
    LaunchedEffect(listed) { selection.retain(listed) }
    val actions = remember(model, onOpen, selected, userSections, delete, client, manyDevices) {
        RowActions(
            model = model,
            onOpen = onOpen,
            archive = { row -> model.archive(row.id) },
            sections = userSections,
            newSection = { chatId -> newSection = chatId ?: "" },
            selected = selected,
            delete = { row -> delete(listOf(row)) },
            selection = selection,
            children = { id -> client?.let { c -> runCatching { c.childSessions(id) }.getOrNull() }.orEmpty() },
            showDevice = manyDevices,
        )
    }
    var moving by remember { mutableStateOf(false) }
    var snoozing by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<SessionRow?>(null) }

    val list = androidx.compose.foundation.lazy.rememberLazyListState()
    val density = androidx.compose.ui.platform.LocalDensity.current
    val barSpace = with(density) { (SEARCH_BAR_HEIGHT + 16.dp).toPx() + WindowInsets.statusBars.asPaddingValues().calculateTopPadding().toPx() }
    var barHidden by remember { mutableFloatStateOf(0f) }
    val barScroll = remember(barSpace) {
        object : androidx.compose.ui.input.nestedscroll.NestedScrollConnection {
            override fun onPreScroll(available: androidx.compose.ui.geometry.Offset, source: androidx.compose.ui.input.nestedscroll.NestedScrollSource): androidx.compose.ui.geometry.Offset {
                barHidden = (barHidden - available.y).coerceIn(0f, barSpace)
                return androidx.compose.ui.geometry.Offset.Zero
            }
        }
    }
    val atTop by remember { derivedStateOf { list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset < 8 } }
    LaunchedEffect(atTop) { if (atTop) barHidden = 0f }
    Box(Modifier.fillMaxSize().nestedScroll(barScroll)) {
        sh.zeron.android.design.WallpaperHero(
            model.wallpaper,
            scrollFade = {
                if (list.firstVisibleItemIndex > 0) 0f
                else 1f - list.firstVisibleItemScrollOffset / (with(density) { 400.dp.toPx() })
            },
        )
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = {
                refreshing = true
                scope.launch {
                    model.refresh()
                    refreshing = false
                }
            },
            state = pull,
            modifier = Modifier.fillMaxSize(),
            indicator = {
                PullToRefreshDefaults.LoadingIndicator(
                    state = pull,
                    isRefreshing = refreshing,
                    modifier = Modifier.align(Alignment.TopCenter).padding(WindowInsets.statusBars.asPaddingValues()),
                )
            },
        ) {
            LazyColumn(
                state = list,
                contentPadding = PaddingValues(top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + SEARCH_BAR_HEIGHT + 16.dp, bottom = bottomPadding),
                modifier = Modifier.fillMaxSize(),
            ) {
                if (subtitle != null) {
                    item("status") {
                        val offline = connectivity?.state == ConnectivityState.OFFLINE
                        Row(
                            Modifier
                                .padding(start = 28.dp, end = 16.dp, top = 4.dp)
                                .then(if (offline) Modifier.clickable(onClickLabel = "Try again") { scope.launch { model.refresh() } } else Modifier),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            if (offline) {
                                ZIcon(ZIcons.Offline, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.error)
                                Spacer(Modifier.width(6.dp))
                            }
                            Text(
                                if (offline) "$subtitle · Tap to retry" else subtitle,
                                style = MaterialTheme.typography.labelLarge,
                                color = if (offline) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
                item("filters") {
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        for (f in Filter.entries) {
                            Pill(
                                f.label,
                                filter == f,
                                onClick = { filter = f },
                                count = when (f) {
                                    Filter.NeedsYou -> counts.second
                                    Filter.Working -> counts.first
                                    else -> null
                                },
                            )
                        }
                    }
                }
                if (ws == null) return@LazyColumn
                val front = ws.front
                // The first chat waiting on you, answered here (the rest are in the Inbox).
                val waiting = if (filter == Filter.All && !selection.active) frontRows(ws).filter { it.indicator == ChatIndicator.AWAITING_INPUT && it.sleepUntilMs == null } else emptyList()
                waiting.firstOrNull()?.let { first ->
                    item("ask/${first.id}") {
                        Box(Modifier.animateItem().padding(horizontal = 16.dp, vertical = 4.dp)) {
                            NeedsYouCard(model, first, 0, 1, onOpen, label = {
                                Text(
                                    if (waiting.size > 1) "1 of ${waiting.size} · Inbox" else "Inbox",
                                    style = MaterialTheme.typography.labelLarge,
                                    color = MaterialTheme.colorScheme.primary,
                                    modifier = Modifier.clip(CircleShape).clickable(enabled = onOpenInbox != null) { onOpenInbox?.invoke() }.padding(6.dp),
                                )
                            })
                        }
                    }
                }
                when (filter) {
                    Filter.All -> {
                        if (front.pinned.isNotEmpty()) {
                            group(
                                "pinned", "Pinned", front.pinned, actions,
                                collapsed = "pinned" in collapsedGroups,
                                onToggle = { model.setGroupCollapsed("pinned", "pinned" !in collapsedGroups) },
                                expanded = "pinned" in expanded,
                                onExpand = expander("pinned"),
                                menu = listOf(MenuAction("Reorder…", ZIcons.Sort) { reorder = true }),
                            )
                        }
                        for (section in front.sections) {
                            group(
                                section.id, section.name, section.sessions, actions,
                                collapsed = section.collapsed,
                                onToggle = { model.setSectionCollapsed(section.id, !section.collapsed) },
                                expanded = section.id in expanded,
                                onExpand = expander(section.id),
                                menu = listOf(
                                    MenuAction("Rename section…", ZIcons.Rename) { renameSection = section },
                                    MenuAction("Delete section", ZIcons.Delete, destructive = true) { model.deleteSection(section.id) },
                                ),
                            )
                        }
                        if (groupByProject) {
                            for (g in projectGroups(front.recent, ws.projects)) {
                                group(
                                    g.id, g.name, g.sessions, actions,
                                    collapsed = g.id in collapsedGroups,
                                    onToggle = { model.setGroupCollapsed(g.id, g.id !in collapsedGroups) },
                                    expanded = g.id in expanded,
                                    onExpand = expander(g.id),
                                )
                            }
                        } else if (front.recent.isNotEmpty()) {
                            group(
                                "recent", "Recent", front.recent, actions,
                                collapsed = "recent" in collapsedGroups,
                                onToggle = { model.setGroupCollapsed("recent", "recent" !in collapsedGroups) },
                                expanded = "recent" in expanded,
                                onExpand = expander("recent"),
                            )
                        }
                    }
                    Filter.NeedsYou -> group("f", null, frontRows(ws).filter { it.indicator == ChatIndicator.AWAITING_INPUT }, actions)
                    Filter.Working -> group("f", null, frontRows(ws).filter { it.indicator == ChatIndicator.WORKING || it.indicator == ChatIndicator.WAITING }, actions)
                    Filter.Pinned -> group("f", null, front.pinned, actions)
                }
                val empty = when (filter) {
                    Filter.All -> front.pinned.isEmpty() && front.sections.isEmpty() && front.recent.isEmpty()
                    Filter.NeedsYou -> counts.second == 0
                    Filter.Working -> counts.first == 0
                    Filter.Pinned -> front.pinned.isEmpty()
                }
                if (empty) item("empty") { EmptyState(filter) }
            }
        }
        StatusBarScrim(list)
        if (selection.active) {
            val picked = selection.ids.toList()
            SelectionBar(
                selection,
                actions = listOf(
                    BarAction("Pin", ZIcons.Pin) { model.togglePins(picked); selection.clear() },
                    BarAction("Move to section", ZIcons.Folder) { moving = true },
                    BarAction("Archive", ZIcons.Archive) { model.archive(picked); selection.clear() },
                ),
                menu = listOfNotNull(
                    picked.singleOrNull()?.let { id -> MenuAction("Rename…", ZIcons.Rename) { renaming = model.row(id) } },
                    MenuAction("Snooze…", ZIcons.Snooze) { snoozing = true },
                    MenuAction("Mark read", ZIcons.Check) { model.markSeenWithUndo(picked); selection.clear() },
                    MenuAction("Delete", ZIcons.Delete, destructive = true) {
                        delete(picked.mapNotNull(model::row))
                        selection.clear()
                    },
                ),
                modifier = Modifier.align(Alignment.TopCenter),
            )
            Box(Modifier.align(Alignment.TopEnd).padding(top = 64.dp, end = 64.dp)) {
                ChoiceMenu(
                    moving,
                    { moving = false },
                    listOf(
                        MenuSection("Move to section", userSections.map { (id, name) ->
                            MenuChoice(name, false, leading = { ZIcon(ZIcons.Folder, null, Modifier.size(20.dp)) }) { model.move(picked, id); selection.clear() }
                        } + listOf(
                            MenuChoice("No section", false, leading = { ZIcon(ZIcons.Home, null, Modifier.size(20.dp)) }, fixed = true) { model.move(picked, null); selection.clear() },
                            MenuChoice("New section…", false, leading = { ZIcon(ZIcons.Plus, null, Modifier.size(20.dp)) }, fixed = true) { newSection = picked.joinToString(SECTION_IDS) },
                        )),
                    ),
                )
                SnoozeMenu(snoozing, { snoozing = false }) { p -> model.sleep(picked, p.untilMs, p.detail); selection.clear() }
            }
        } else SessionsSearchBar(
            onSearch = onSearch,
            onSettings = onSettings,
            account = model.accountName,
            actions = searchActions,
            menu = { open, dismiss ->
                ActionMenu(
                    open,
                    dismiss,
                    listOf(
                        MenuAction("Select", ZIcons.Select) { selection.start() },
                        MenuAction("New section…", ZIcons.Folder) { newSection = "" },
                        MenuAction("Collapse all", ZIcons.Collapse) {
                            val front = ws?.front ?: return@MenuAction
                            for (section in front.sections) if (!section.collapsed) model.setSectionCollapsed(section.id, true)
                            val local = listOf("pinned", "recent") +
                                if (groupByProject) projectGroups(front.recent, ws.projects).map { it.id } else emptyList()
                            local.forEach { model.setGroupCollapsed(it, true) }
                        },
                        MenuAction("Group by project", ZIcons.Project, checked = groupByProject) { model.setGroupByProject(!groupByProject) },
                        MenuAction("Archived", ZIcons.Archive, onClick = onArchived),
                    ),
                )
            },
            modifier = Modifier
                .align(Alignment.TopCenter)
                .graphicsLayer { translationY = -barHidden },
        )
    }

    newSection?.let { chatId ->
        TextPromptDialog("New section", "", "Create", ZIcons.Folder, onDismiss = { newSection = null }) { name ->
            val id = model.createSection(name)
            val ids = chatId.split(SECTION_IDS).filter { it.isNotEmpty() }
            if (id != null && ids.isNotEmpty()) model.move(ids, id)
            selection.clear()
        }
    }
    renaming?.let { row ->
        RenameDialog(row.title, onDismiss = { renaming = null }) {
            model.rename(row.id, it)
            selection.clear()
        }
    }
    renameSection?.let { section ->
        TextPromptDialog("Rename section", section.name, "Rename", ZIcons.Rename, onDismiss = { renameSection = null }) { name ->
            model.renameSection(section.id, name)
        }
    }
    if (reorder && ws != null) ReorderPinsSheet(model, ws.front.pinned) { reorder = false }
}

class RowActions(
    val model: AppModel,
    val onOpen: (String) -> Unit,
    val archive: (SessionRow) -> Unit,
    val sections: List<Pair<String, String>>,
    val newSection: (String?) -> Unit,
    val selected: String? = null,
    val delete: (SessionRow) -> Unit = { model.deleteWithUndo(listOf(it.id)) },
    /** Home's select mode; null where rows keep their long-press menu (search). */
    val selection: SelectionState? = null,
    /** A row's side chats and delegated agents, for its chips. */
    val children: (String) -> List<SessionRow> = { emptyList() },
    /** More than one computer runs sessions: rows say which one. */
    val showDevice: Boolean = false,
)

/** Joins chat ids waiting for a section that is being created. */
private const val SECTION_IDS = "\n"

/**
 * Deletes sessions with Undo ([AppModel.deleteWithUndo]). A Cloud session asks first instead,
 * because its machine can't be brought back. [onDeleted] runs once the delete is under way.
 */
@Composable
fun rememberSessionDelete(model: AppModel, onDeleted: () -> Unit = {}): (List<SessionRow>) -> Unit {
    var asking by remember { mutableStateOf<List<SessionRow>?>(null) }
    val after by androidx.compose.runtime.rememberUpdatedState(onDeleted)
    asking?.let { rows ->
        val name = rows.singleOrNull()?.takeIf { it.hasTitle }?.title
        AlertDialog(
            onDismissRequest = { asking = null },
            icon = { ZIcon(ZIcons.Delete, null) },
            title = { Text(if (rows.size == 1) "Delete session?" else "Delete ${rows.size} sessions?") },
            text = {
                Text(
                    if (rows.size == 1) {
                        (if (name != null) "\u201C$name\u201D" else "This session") +
                            " and its Cloud machine will be permanently deleted, with anything not pushed from it. This can\u2019t be undone."
                    } else {
                        "Their Cloud machines will be permanently deleted, with anything not pushed from them. This can\u2019t be undone."
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    asking = null
                    model.deleteWithUndo(rows.map { it.id })
                    after()
                }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { asking = null }) { Text("Cancel") } },
        )
    }
    return remember(model) {
        { rows ->
            if (rows.any { it.isCloud }) {
                asking = rows
            } else {
                model.deleteWithUndo(rows.map { it.id })
                after()
            }
        }
    }
}

/** Rows a home-page group shows until "Show all": long lists were slow to scroll and hard to scan. */
internal const val GROUP_PREVIEW = 5

/** What a group lists under its header: [shown] rows, then a "Show all" / "Show less" button labelled [toggle] (null: none). */
internal data class GroupRows<T>(val shown: List<T>, val toggle: String?)

/** A [cappable] group longer than [GROUP_PREVIEW] shows its first rows until [expanded]; a [collapsed] one shows nothing. */
internal fun <T> groupRows(rows: List<T>, collapsed: Boolean, cappable: Boolean, expanded: Boolean): GroupRows<T> = when {
    collapsed -> GroupRows(emptyList(), null)
    !cappable || rows.size <= GROUP_PREVIEW -> GroupRows(rows, null)
    expanded -> GroupRows(rows, "Show less")
    else -> GroupRows(rows.take(GROUP_PREVIEW), "Show all ${rows.size}")
}

private fun LazyListScope.group(
    id: String,
    title: String?,
    rows: List<SessionRow>,
    actions: RowActions,
    collapsed: Boolean = false,
    onToggle: (() -> Unit)? = null,
    menu: List<MenuAction> = emptyList(),
    /** Showing every row; with [onExpand], the group otherwise shows [GROUP_PREVIEW]. */
    expanded: Boolean = false,
    onExpand: ((Boolean) -> Unit)? = null,
) {
    val selecting = actions.selection?.active == true
    if (title != null) {
        item("h-$id") {
            var open by remember { mutableStateOf(false) }
            if (selecting) {
                Row(
                    Modifier.animateItem().fillMaxWidth().padding(start = 28.dp, end = 12.dp, top = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                        Text(title, style = MaterialTheme.typography.titleSmallEmphasized, color = MaterialTheme.colorScheme.primary, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                        Spacer(Modifier.width(8.dp))
                        Text("${rows.size}", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    val all = actions.selection?.ids?.containsAll(rows.map { it.id }) == true
                    TextButton(onClick = { actions.selection?.toggleAll(rows.map { it.id }) }) { Text(if (all) "Deselect all" else "Select all") }
                }
                return@item
            }
            Box(Modifier.animateItem()) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .combinedClickable(
                            onClick = { onToggle?.invoke() },
                            onLongClick = if (menu.isNotEmpty()) ({ open = true }) else null,
                        )
                        .padding(start = 28.dp, end = 12.dp, top = 20.dp, bottom = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                        Text(title, style = MaterialTheme.typography.titleSmallEmphasized, color = MaterialTheme.colorScheme.primary, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                        Spacer(Modifier.width(8.dp))
                        Text("${rows.size}", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    if (menu.isNotEmpty()) {
                        IconButton(onClick = { open = true }, modifier = Modifier.size(32.dp)) {
                            ZIcon(ZIcons.More, "$title options", Modifier.size(18.dp))
                        }
                    }
                    if (onToggle != null) {
                        IconButton(onClick = onToggle, modifier = Modifier.size(32.dp)) {
                            ZIcon(if (collapsed) ZIcons.ChevronDown else ZIcons.ChevronUp, if (collapsed) "Expand" else "Collapse", Modifier.size(18.dp))
                        }
                    }
                }
                Box(Modifier.align(Alignment.TopEnd).padding(end = 12.dp, top = 20.dp)) { ActionMenu(open, { open = false }, menu) }
            }
        }
    } else {
        item("h-$id") { Spacer(Modifier.height(8.dp)) }
    }
    val (shown, toggle) = groupRows(rows, collapsed, cappable = onExpand != null, expanded)
    itemsIndexed(shown, key = { _, r -> "$id/${r.id}" }) { i, row ->
        Box(Modifier.animateItem().padding(horizontal = 16.dp).padding(bottom = ListItemDefaults.SegmentedGap)) {
            SessionItem(row, i, shown.size, actions)
        }
    }
    if (toggle != null) {
        item("more-$id") {
            Box(Modifier.animateItem().fillMaxWidth().padding(horizontal = 16.dp), contentAlignment = Alignment.CenterStart) {
                TextButton(onClick = { onExpand?.invoke(!expanded) }) { Text(toggle) }
            }
        }
    }
}

@Composable
fun cardColor() = if (LocalDarkTheme.current) MaterialTheme.colorScheme.surfaceContainer else MaterialTheme.colorScheme.surfaceContainerLowest

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SessionItem(row: SessionRow, index: Int, count: Int, actions: RowActions) {
    var menu by remember { mutableStateOf(false) }
    var moving by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    val haptics = LocalHapticFeedback.current
    val model = actions.model
    val selection = actions.selection
    val selecting = selection?.active == true
    val picked = selection != null && row.id in selection
    val children = remember(row, actions.children) { actions.children(row.id) }
    Box {
        SegmentedListItem(
            onClick = { if (selecting) selection?.toggle(row.id) else actions.onOpen(row.id) },
            onLongClick = {
                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                // Home: a long press selects (the selection bar holds the actions). Search keeps the menu.
                when {
                    selection == null -> menu = true
                    selecting -> selection.toggle(row.id)
                    else -> selection.begin(row.id)
                }
            },
            shapes = segmentedShapes(index, count),
            colors = ListItemDefaults.segmentedColors(
                containerColor = if (picked || row.id == actions.selected) MaterialTheme.colorScheme.secondaryContainer else cardColor(),
            ),
            leadingContent = { if (picked) SelectTile(true) else HarnessTile(row) },
            supportingContent = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Subline(row)
                    RowChips(row, children, actions.showDevice)
                }
            },
            trailingContent = {
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    // Search lists archived sessions too: say so.
                    if (row.archived) ArchivedTag() else StatusLabel(row)
                    row.pullRequest?.let { PrBadge(it.number, it.state) }
                }
            },
        ) {
            Text(
                row.title,
                style = if (row.unseen) MaterialTheme.typography.titleMediumEmphasized else MaterialTheme.typography.titleMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        ActionMenu(
            menu,
            { menu = false },
            listOf(
                MenuAction(if (row.pinned) "Unpin" else "Pin", ZIcons.Pin) { model.setPinned(row.id, !row.pinned) },
                MenuAction("Move to section…", ZIcons.Folder) { moving = true },
                MenuAction("Rename…", ZIcons.Rename) { renaming = true },
                MenuAction("Archive", ZIcons.Archive) { actions.archive(row) },
                MenuAction("Delete", ZIcons.Delete, destructive = true) { actions.delete(row) },
            ),
        )
        ChoiceMenu(
            moving,
            { moving = false },
            listOf(
                MenuSection("Move to section", actions.sections.map { (id, name) ->
                    MenuChoice(name, row.sectionId == id, leading = { ZIcon(ZIcons.Folder, null, Modifier.size(20.dp)) }) { model.move(row.id, id) }
                } + listOf(
                    MenuChoice("No section", row.sectionId == null, leading = { ZIcon(ZIcons.Home, null, Modifier.size(20.dp)) }, fixed = true) { model.move(row.id, null) },
                    MenuChoice("New section…", false, leading = { ZIcon(ZIcons.Plus, null, Modifier.size(20.dp)) }, fixed = true) { actions.newSection(row.id) },
                )),
            ),
        )
    }
    if (renaming) RenameDialog(row.title, onDismiss = { renaming = false }) { model.rename(row.id, it) }
}

@Composable
fun HarnessTile(row: SessionRow) {
    val tone = ProjectColors.color(row.colorIndex(), LocalDarkTheme.current)
    Box(
        Modifier.size(48.dp).clip(RoundedCornerShape(16.dp)).background(tone.copy(alpha = if (LocalDarkTheme.current) 0.18f else 0.12f)),
        contentAlignment = Alignment.Center,
    ) { HarnessMark(row.harness, 24.dp, tint = MaterialTheme.colorScheme.onSurface) }
}

internal fun waitingLine(row: SessionRow): String? = waitingParts(row)?.let { (first, more) -> first + more }

internal fun waitingParts(row: SessionRow): Pair<String, String>? {
    val first = row.waitingOn.firstOrNull() ?: return null
    val more = row.waitingOn.size - 1
    return "Waiting on $first" to if (more > 0) " (+$more more)" else ""
}

@Composable
private fun Subline(row: SessionRow) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val waiting = waitingParts(row)
    Row(verticalAlignment = Alignment.CenterVertically) {
        val project = row.project
        if (project != null) {
            ProjectTile(project.name, project.colorIndex.toInt(), 16.dp)
            Spacer(Modifier.width(6.dp))
        }
        if (waiting != null) {
            val (first, more) = waiting
            Text(first, style = MaterialTheme.typography.bodyMedium, color = muted, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            if (more.isNotEmpty()) Text(more, style = MaterialTheme.typography.bodyMedium, color = muted, maxLines = 1, softWrap = false)
            return@Row
        }
        Text(
            project?.name ?: row.deviceName ?: "No project",
            style = MaterialTheme.typography.bodyMedium,
            color = muted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false),
        )
        row.branch?.takeIf { it.isNotEmpty() }?.let { branch ->
            Spacer(Modifier.width(10.dp))
            ZIcon(ZIcons.Branch, null, Modifier.size(14.dp), tint = muted.copy(alpha = 0.7f))
            Spacer(Modifier.width(3.dp))
            Text(branch, style = MaterialTheme.typography.bodyMedium, color = muted.copy(alpha = 0.7f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** "2 agents", "1 side chat" and, with several computers, which one it runs on. */
@Composable
private fun RowChips(row: SessionRow, children: List<SessionRow>, showDevice: Boolean) {
    val live = children.filter { !it.archived }
    val agents = live.filter { it.delegated }
    val sides = live.filter { !it.delegated }
    val device = row.deviceName?.takeIf { showDevice && row.project != null && !row.isCloud }
    if (agents.isEmpty() && sides.isEmpty() && device == null) return
    val scheme = MaterialTheme.colorScheme
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        if (agents.isNotEmpty()) {
            val asking = agents.any { it.indicator == ChatIndicator.AWAITING_INPUT }
            val working = agents.count { it.indicator == ChatIndicator.WORKING || it.indicator == ChatIndicator.WAITING }
            RowChip(
                ZIcons.Bot,
                if (working > 0) "$working working" else "${agents.size} agent${if (agents.size == 1) "" else "s"}",
                if (asking) attentionContainer() else scheme.primaryContainer,
                if (asking) warningColor() else scheme.onPrimaryContainer,
            )
        }
        if (sides.isNotEmpty()) RowChip(ZIcons.SideChats, "${sides.size} side chat${if (sides.size == 1) "" else "s"}", chipContainer(), scheme.onSurfaceVariant)
        if (device != null) RowChip(if (row.deviceOnline) ZIcons.Laptop else ZIcons.Offline, device, chipContainer(), scheme.onSurfaceVariant)
    }
}

@Composable
private fun RowChip(@androidx.annotation.DrawableRes icon: Int, text: String, container: androidx.compose.ui.graphics.Color, content: androidx.compose.ui.graphics.Color) {
    Surface(shape = RoundedCornerShape(8.dp), color = container, contentColor = content) {
        Row(Modifier.padding(horizontal = 7.dp, vertical = 3.dp), verticalAlignment = Alignment.CenterVertically) {
            ZIcon(icon, null, Modifier.size(14.dp))
            Spacer(Modifier.width(4.dp))
            Text(text, style = MaterialTheme.typography.labelMedium, maxLines = 1)
        }
    }
}

@Composable
private fun ArchivedTag() {
    Surface(shape = RoundedCornerShape(8.dp), color = MaterialTheme.colorScheme.surfaceContainerHighest, contentColor = MaterialTheme.colorScheme.onSurfaceVariant) {
        Row(Modifier.padding(horizontal = 6.dp, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            ZIcon(ZIcons.Archive, null, Modifier.size(13.dp))
            Spacer(Modifier.width(3.dp))
            Text("Archived", style = MaterialTheme.typography.labelMedium)
        }
    }
}

@Composable
fun PrBadge(number: ULong, state: PullRequestState) {
    val tone = when (state) {
        PullRequestState.OPEN -> successColor()
        PullRequestState.MERGED -> MaterialTheme.colorScheme.primary
        PullRequestState.CLOSED -> MaterialTheme.colorScheme.error
    }
    Surface(shape = RoundedCornerShape(8.dp), color = tone.copy(alpha = 0.12f), contentColor = tone) {
        Row(Modifier.padding(horizontal = 6.dp, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            ZIcon(ZIcons.PullRequest, null, Modifier.size(13.dp))
            Spacer(Modifier.width(3.dp))
            Text("$number", style = MaterialTheme.typography.labelMediumEmphasized)
        }
    }
}

@Composable
fun RenameDialog(current: String, onDismiss: () -> Unit, onRename: (String) -> Unit) =
    TextPromptDialog("Rename session", current, "Rename", ZIcons.Rename, onDismiss, onRename)

@Composable
fun TextPromptDialog(title: String, current: String, confirm: String, icon: Int, onDismiss: () -> Unit, onConfirm: (String) -> Unit) {
    // The whole name starts selected, so typing replaces it (the cursor otherwise sits before it).
    var field by remember {
        mutableStateOf(androidx.compose.ui.text.input.TextFieldValue(current, androidx.compose.ui.text.TextRange(0, current.length)))
    }
    val text = field.text
    val focus = remember { androidx.compose.ui.focus.FocusRequester() }
    androidx.compose.runtime.LaunchedEffect(Unit) { focus.requestFocus() }
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { ZIcon(icon, null) },
        title = { Text(title) },
        text = {
            OutlinedTextField(
                field, { field = it },
                singleLine = true,
                shape = RoundedCornerShape(16.dp),
                modifier = Modifier.focusRequester(focus),
            )
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(text.trim()); onDismiss() }, enabled = text.isNotBlank()) { Text(confirm) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ReorderPinsSheet(model: AppModel, pinned: List<SessionRow>, onDismiss: () -> Unit) {
    val sheet = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true)
    androidx.compose.material3.ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet, containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
        Text("Reorder pinned", style = MaterialTheme.typography.headlineSmallEmphasized, modifier = Modifier.padding(start = 24.dp, bottom = 16.dp))
        LazyColumn(contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp)) {
            itemsIndexed(pinned, key = { _, r -> r.id }) { i, row ->
                SegmentedListItem(
                    onClick = {},
                    shapes = segmentedShapes(i, pinned.size),
                    colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
                    leadingContent = { HarnessTile(row) },
                    trailingContent = {
                        Row {
                            IconButton(onClick = { model.movePin(row.id, pinned.getOrNull(i - 2)?.id, pinned[i - 1].id) }, enabled = i > 0) {
                                ZIcon(ZIcons.ChevronUp, "Move up", Modifier.size(20.dp))
                            }
                            IconButton(onClick = { model.movePin(row.id, pinned[i + 1].id, pinned.getOrNull(i + 2)?.id) }, enabled = i < pinned.size - 1) {
                                ZIcon(ZIcons.ChevronDown, "Move down", Modifier.size(20.dp))
                            }
                        }
                    },
                    modifier = Modifier.animateItem().padding(bottom = ListItemDefaults.SegmentedGap),
                ) { Text(row.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            }
        }
    }
}

@Composable
private fun EmptyState(filter: Filter) {
    Column(Modifier.fillMaxWidth().padding(48.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        ZIcon(ZIcons.Chat, null, Modifier.size(40.dp), tint = MaterialTheme.colorScheme.outline)
        Spacer(Modifier.height(12.dp))
        Text(
            when (filter) {
                Filter.All -> "No sessions yet"
                Filter.NeedsYou -> "Nothing needs you"
                Filter.Working -> "No agents working"
                Filter.Pinned -> "Nothing pinned"
            },
            style = MaterialTheme.typography.titleLarge,
        )
    }
}
