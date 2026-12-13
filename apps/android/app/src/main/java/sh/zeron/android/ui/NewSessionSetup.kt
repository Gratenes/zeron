package sh.zeron.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.DeviceView
import uniffi.zeron_core.ProjectView

/** Where a New session picker sits in the setup list; null shows it as a composer chip. */
internal class SetupSlot(val index: Int, val count: Int)

/** One "Where and how" row: what it sets, its value, and a chevron. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun SetupRow(
    slot: SetupSlot,
    caption: String,
    title: String,
    tile: @Composable () -> Unit,
    onClick: () -> Unit,
    detail: (@Composable () -> Unit)? = null,
    badge: (@Composable () -> Unit)? = null,
) {
    SegmentedListItem(
        onClick = onClick,
        shapes = segmentedShapes(slot.index, slot.count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        leadingContent = {
            Box(
                Modifier.size(48.dp).clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainerHigh),
                contentAlignment = Alignment.Center,
            ) { tile() }
        },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                badge?.let {
                    it()
                    Spacer(Modifier.width(8.dp))
                }
                ZIcon(ZIcons.ChevronRight, null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column {
            Text(caption, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                detail?.invoke()
            }
        }
    }
}

/** A small rounded label in a row's trailing slot ("High"). */
@Composable
internal fun SetupBadge(text: String) {
    Surface(shape = RoundedCornerShape(10.dp), color = chipContainer(), contentColor = MaterialTheme.colorScheme.onSurfaceVariant) {
        Text(text, style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp))
    }
}

/** "· online · 4 running" after a device name. */
@Composable
internal fun DeviceStatusDetail(online: Boolean, running: Int) {
    val color = if (online) onlineColor() else MaterialTheme.colorScheme.onSurfaceVariant
    val text = buildString {
        append(" · ")
        append(if (online) "online" else "offline")
        if (running > 0) append(" · $running running")
    }
    Text(text, style = MaterialTheme.typography.labelLarge, color = color, maxLines = 1)
}

@Composable
internal fun onlineColor(): Color = if (sh.zeron.android.design.LocalDarkTheme.current) Color(0xFF4ADE80) else Color(0xFF15803D)

/** One place a new session can run. */
internal data class RunOnChoice(
    val key: String,
    val title: String,
    val subtitle: String,
    val icon: Int,
    val online: Boolean,
    val selected: Boolean,
    val enabled: Boolean,
    val onPick: () -> Unit,
)

/** What the Run on sheet lists for a project: its checkouts first, then Cloud and devices without it. */
internal fun runOnSections(
    project: ProjectView?,
    projects: List<ProjectView>,
    hosts: List<DeviceView>,
    running: Map<String, Int>,
    selectedProject: String?,
    selectedHost: String?,
    onCloud: Boolean,
): Pair<List<RunOnDevice>, List<RunOnDevice>> {
    fun subtitle(d: DeviceView?, online: Boolean, extra: String?): String = listOfNotNull(
        d?.platform?.let(::platformLabel),
        if (!online) "Offline" else running[d?.id]?.takeIf { it > 0 }?.let { "$it running" } ?: "Idle",
        extra,
        d?.version?.let { "v$it" },
    ).joinToString(" · ")
    if (project == null) {
        val here = hosts.map { h -> RunOnDevice(h.id, null, h.name, subtitle(h, h.online || h.isSelf, null), h, h.online || h.isSelf, !onCloud && h.id == selectedHost, true) }
        return here to emptyList()
    }
    val checkouts = projects.filter { it.groupKey == project.groupKey && !it.isCloud }
        .sortedWith(compareBy({ (it.deviceName ?: "").lowercase() }, { it.path }))
    val shared = checkouts.groupBy { it.deviceId }.filterValues { it.size > 1 }.keys
    val has = checkouts.map { p ->
        val d = hosts.firstOrNull { it.id == p.deviceId }
        RunOnDevice(p.deviceId, p.id, p.deviceName ?: d?.name ?: "Device", subtitle(d, p.deviceOnline, if (p.deviceId in shared) p.path else null), d, p.deviceOnline, !onCloud && p.id == selectedProject, true)
    }
    val without = hosts.filter { h -> checkouts.none { it.deviceId == h.id } }.map { h ->
        RunOnDevice(h.id, null, h.name, "Doesn't have ${project.groupName.ifEmpty { project.name }}", h, h.online || h.isSelf, false, false)
    }
    return has to without
}

internal data class RunOnDevice(
    val deviceId: String,
    val projectId: String?,
    val title: String,
    val subtitle: String,
    val device: DeviceView?,
    val online: Boolean,
    val selected: Boolean,
    val enabled: Boolean,
)

/** Run on: which device (or Cloud) a new session runs on. Sessions keep running there with the phone closed. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun RunOnSheet(
    project: ProjectView?,
    has: List<RunOnDevice>,
    others: List<RunOnDevice>,
    cloud: RunOnChoice?,
    onPick: (RunOnDevice) -> Unit,
    onDismiss: () -> Unit,
) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet, containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
        LazyColumn(contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
            item("title") {
                Column(Modifier.padding(start = 8.dp, bottom = 12.dp)) {
                    Text("Run on", style = MaterialTheme.typography.headlineSmallEmphasized)
                    val name = project?.groupName?.ifEmpty { project.name }
                    Text(
                        when {
                            name == null -> "No project: it runs in the device's home folder"
                            has.size == 1 -> "$name is checked out on 1 device"
                            else -> "$name is checked out on ${has.size} devices"
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            item("h-has") { RunOnHeader(if (project == null) "Your devices" else "Has this project", has.size) }
            has.forEachIndexed { i, d -> item("d-${d.projectId ?: d.deviceId}") { RunOnRow(d, SetupSlot(i, has.size)) { onPick(d) } } }
            val rest = listOfNotNull<Any>(cloud) + others
            if (rest.isNotEmpty()) {
                item("h-other") { RunOnHeader("Other places", rest.size) }
                rest.forEachIndexed { i, r ->
                    item("o-$i") {
                        when (r) {
                            is RunOnChoice -> RunOnCloudRow(r, SetupSlot(i, rest.size))
                            is RunOnDevice -> RunOnRow(r, SetupSlot(i, rest.size)) { onPick(r) }
                        }
                    }
                }
            }
            item("note") {
                Text(
                    "Sessions keep running on the device you pick, with this phone closed.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = 8.dp, top = 16.dp),
                )
            }
        }
    }
}

@Composable
private fun RunOnHeader(title: String, count: Int) {
    Row(Modifier.padding(start = 8.dp, top = 12.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.titleSmallEmphasized, color = MaterialTheme.colorScheme.primary)
        Spacer(Modifier.width(8.dp))
        Text("$count", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun RunOnRow(d: RunOnDevice, slot: SetupSlot, onClick: () -> Unit) {
    RunOnItem(
        slot,
        icon = d.device?.let(::deviceIcon) ?: ZIcons.Laptop,
        title = d.title,
        subtitle = d.subtitle,
        online = d.online,
        selected = d.selected,
        enabled = d.enabled,
        onClick = onClick,
    )
}

@Composable
private fun RunOnCloudRow(c: RunOnChoice, slot: SetupSlot) {
    RunOnItem(slot, c.icon, c.title, c.subtitle, c.online, c.selected, c.enabled, c.onPick)
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun RunOnItem(
    slot: SetupSlot,
    icon: Int,
    title: String,
    subtitle: String,
    online: Boolean,
    selected: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    SegmentedListItem(
        onClick = { if (enabled) onClick() },
        enabled = enabled,
        shapes = segmentedShapes(slot.index, slot.count),
        colors = ListItemDefaults.segmentedColors(containerColor = if (selected) MaterialTheme.colorScheme.secondaryContainer else cardColor()),
        leadingContent = {
            Box(
                Modifier.size(48.dp).clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainerHigh),
                contentAlignment = Alignment.Center,
            ) { ZIcon(icon, null, Modifier.size(24.dp)) }
        },
        supportingContent = { Text(subtitle, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        trailingContent = { RadioButton(selected = selected, onClick = if (enabled) onClick else null, enabled = enabled) },
        modifier = Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.55f),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Spacer(Modifier.width(8.dp))
            Box(Modifier.size(9.dp).clip(CircleShape).background(if (online) onlineColor() else MaterialTheme.colorScheme.outlineVariant))
        }
    }
}
