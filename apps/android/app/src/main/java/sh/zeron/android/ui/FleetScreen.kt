package sh.zeron.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.zeron.android.core.AppModel
import sh.zeron.android.design.LocalDarkTheme
import sh.zeron.android.design.ProjectColors
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.ChatIndicator
import uniffi.zeron_core.DeviceView
import uniffi.zeron_core.ProjectView
import uniffi.zeron_core.PullRequestState
import uniffi.zeron_core.SessionRow
import uniffi.zeron_core.WorkspaceSnapshot

/** A repository, wherever it is checked out: one row per [ProjectView.groupKey]. */
internal data class FleetProject(
    val key: String,
    val name: String,
    val colorIndex: Int,
    val projects: List<ProjectView>,
    val sessions: Int,
    val openPullRequests: Int,
) {
    val deviceNames: List<String> get() = projects.mapNotNull { it.deviceName }.distinct()
}

internal fun fleetProjects(ws: WorkspaceSnapshot): List<FleetProject> =
    ws.projects.groupBy { it.groupKey.ifEmpty { it.id } }.map { (key, group) ->
        val sessions = group.flatMap { it.sessions }.filter { !it.archived && it.parentChatId == null }
        FleetProject(
            key = key,
            name = group.first().groupName.ifEmpty { group.first().name },
            colorIndex = group.first().colorIndex.toInt(),
            projects = group,
            sessions = sessions.size,
            openPullRequests = sessions.mapNotNull { it.pullRequest }.filter { it.state == PullRequestState.OPEN }.distinctBy { it.number }.size,
        )
    }.sortedWith(compareByDescending<FleetProject> { it.sessions }.thenBy { it.name.lowercase() })

/** Sessions working or waiting on each device. */
internal fun runningByDevice(rows: List<SessionRow>): Map<String, Int> =
    rows.filter { it.indicator == ChatIndicator.WORKING || it.indicator == ChatIndicator.WAITING }.groupingBy { it.deviceId }.eachCount()

internal fun fleetSummary(devices: List<DeviceView>, running: Int): String {
    val hosts = devices.filter { it.isExecutionHost }
    val online = hosts.count { it.online || it.isSelf }
    return listOfNotNull(
        "$online of ${hosts.size} device${if (hosts.size == 1) "" else "s"} online",
        if (running > 0) "$running session${if (running == 1) "" else "s"} running" else null,
    ).joinToString(" · ")
}

internal fun platformLabel(platform: String): String = when (platform.lowercase()) {
    "linux" -> "Linux"
    "macos", "darwin" -> "macOS"
    "windows", "win32" -> "Windows"
    "android" -> "Android"
    "ios" -> "iOS"
    else -> platform.replaceFirstChar { it.uppercase() }
}

@androidx.annotation.DrawableRes
internal fun deviceIcon(device: DeviceView): Int = when {
    !device.isExecutionHost -> ZIcons.Phone
    device.platform.lowercase() == "linux" -> ZIcons.Server
    device.platform.lowercase() == "windows" -> ZIcons.Monitor
    else -> ZIcons.Laptop
}

/** What a tap on a Fleet project passes on: the repository and its checkouts. */
data class FleetProjectRef(val key: String, val name: String, val projectIds: List<String>)

@Composable
fun FleetScreen(
    model: AppModel,
    onOpenDevice: (DeviceView) -> Unit,
    onOpenProject: (FleetProjectRef) -> Unit,
    onNewProject: () -> Unit,
    bottomPadding: Dp = 112.dp,
    cards: @Composable () -> Unit = {},
) {
    val workspace by model.workspace.collectAsState()
    val ws = workspace
    val rows = remember(ws) { ws?.let(::frontRows).orEmpty() }
    val running = remember(rows) { runningByDevice(rows) }
    val devices = remember(ws) {
        ws?.devices.orEmpty().filter { it.isExecutionHost || it.isSelf }
            .sortedWith(compareByDescending<DeviceView> { it.online || it.isSelf }.thenBy { it.name.lowercase() })
    }
    val projects = remember(ws) { ws?.let(::fleetProjects).orEmpty() }
    val list = rememberLazyListState()
    Box(Modifier.fillMaxSize()) {
        LazyColumn(
            state = list,
            contentPadding = PaddingValues(top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 8.dp, bottom = bottomPadding),
            modifier = Modifier.fillMaxSize(),
        ) {
            item("header") { ScreenHeader("Fleet", fleetSummary(devices, running.values.sum())) }
            item("cards") { cards() }
            item("h-devices") { FleetSection("Devices", devices.size) }
            itemsIndexed(devices, key = { _, d -> "device/${d.id}" }) { i, d ->
                Box(Modifier.animateItem().padding(horizontal = 16.dp).padding(bottom = ListItemDefaults.SegmentedGap)) {
                    DeviceRow(model, d, running[d.id] ?: 0, i, devices.size) { onOpenDevice(d) }
                }
            }
            item("h-projects") { FleetSection("Projects", projects.size, action = "New project", onAction = onNewProject) }
            itemsIndexed(projects, key = { _, p -> "project/${p.key}" }) { i, p ->
                Box(Modifier.animateItem().padding(horizontal = 16.dp).padding(bottom = ListItemDefaults.SegmentedGap)) {
                    ProjectRow(p, i, projects.size) { onOpenProject(FleetProjectRef(p.key, p.name, p.projects.map { it.id })) }
                }
            }
        }
        StatusBarScrim(list)
    }
}

@Composable
private fun FleetSection(title: String, count: Int, action: String? = null, onAction: () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(start = 28.dp, end = 12.dp, top = 20.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.titleSmallEmphasized, color = MaterialTheme.colorScheme.primary)
        Spacer(Modifier.width(8.dp))
        Text("$count", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        if (action != null) androidx.compose.material3.TextButton(onClick = onAction) { Text(action) }
    }
}

/** A device; long-press to rename it, or — offline and not this phone — remove it (the desktop's Devices page). */
@OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun DeviceRow(model: AppModel, d: DeviceView, running: Int, index: Int, count: Int, onClick: () -> Unit) {
    val online = d.online || d.isSelf
    val scheme = MaterialTheme.colorScheme
    var menu by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    var renaming by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    var removing by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    val haptics = androidx.compose.ui.platform.LocalHapticFeedback.current
    Box {
    SegmentedListItem(
        onClick = onClick,
        onLongClick = {
            haptics.performHapticFeedback(androidx.compose.ui.hapticfeedback.HapticFeedbackType.LongPress)
            menu = true
        },
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        modifier = Modifier.alpha(if (online) 1f else 0.62f),
        leadingContent = {
            Box(Modifier.size(48.dp).clip(RoundedCornerShape(16.dp)).background(chipContainer()), contentAlignment = Alignment.Center) {
                ZIcon(deviceIcon(d), null, Modifier.size(24.dp), tint = scheme.onSurfaceVariant)
            }
        },
        supportingContent = {
            Text(
                listOfNotNull(
                    if (d.isSelf) "This phone" else if (!online) "Offline" else platformLabel(d.platform),
                    d.version?.let { "v$it" },
                    if (running > 0) "$running running" else if (d.sessionCount > 0u) "${d.sessionCount} session${if (d.sessionCount == 1u) "" else "s"}" else null,
                ).joinToString(" · "),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        trailingContent = { ZIcon(ZIcons.ChevronRight, null, Modifier.size(18.dp), tint = scheme.outline) },
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(d.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Spacer(Modifier.width(8.dp))
            Box(Modifier.size(9.dp).clip(CircleShape).background(if (online) successColor() else scheme.outlineVariant))
        }
    }
    ActionMenu(
        menu,
        { menu = false },
        listOfNotNull(
            MenuAction("Rename…", ZIcons.Rename) { renaming = true },
            if (!online) MenuAction("Remove from workspace", ZIcons.Delete, destructive = true) { removing = true } else null,
        ),
    )
    }
    if (renaming) {
        TextPromptDialog("Rename device", d.name, "Rename", ZIcons.Rename, { renaming = false }) { model.renameDevice(d.id, it) }
    }
    if (removing) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { removing = false },
            icon = { ZIcon(ZIcons.Delete, null) },
            title = { Text("Remove “${d.name}”?") },
            text = { Text("It disappears from your devices everywhere. Its sessions and projects stay, so you can still read them, and nothing on the computer itself is deleted. If Zeron opens on it again, it comes back.") },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = {
                    removing = false
                    model.removeDevice(d.id, d.name)
                }) { Text("Remove device", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { androidx.compose.material3.TextButton(onClick = { removing = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun ProjectRow(p: FleetProject, index: Int, count: Int, onClick: () -> Unit) {
    val tone = ProjectColors.color(p.colorIndex, LocalDarkTheme.current)
    SegmentedListItem(
        onClick = onClick,
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        leadingContent = {
            Box(
                Modifier.size(48.dp).clip(RoundedCornerShape(16.dp)).background(tone.copy(alpha = if (LocalDarkTheme.current) 0.2f else 0.14f)),
                contentAlignment = Alignment.Center,
            ) { ZIcon(ZIcons.Folder, null, Modifier.size(24.dp), tint = tone) }
        },
        supportingContent = {
            val devices = p.deviceNames
            Text(
                listOfNotNull(
                    when (devices.size) {
                        0 -> null
                        1 -> devices[0]
                        else -> "${devices.size} devices"
                    },
                    "${p.sessions} session${if (p.sessions == 1) "" else "s"}",
                ).joinToString(" · "),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (p.openPullRequests > 0) {
                    Surface(shape = RoundedCornerShape(8.dp), color = successColor().copy(alpha = 0.12f), contentColor = successColor()) {
                        Row(Modifier.padding(horizontal = 8.dp, vertical = 3.dp), verticalAlignment = Alignment.CenterVertically) {
                            ZIcon(ZIcons.PullRequest, null, Modifier.size(14.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("${p.openPullRequests} open", style = MaterialTheme.typography.labelLargeEmphasized)
                        }
                    }
                    Spacer(Modifier.width(8.dp))
                }
                ZIcon(ZIcons.ChevronRight, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.outline)
            }
        },
    ) { Text(p.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
}
