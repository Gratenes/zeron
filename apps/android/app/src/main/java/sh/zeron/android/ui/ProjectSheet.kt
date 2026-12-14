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
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.zeron.android.core.AppModel
import sh.zeron.android.design.LocalDarkTheme
import sh.zeron.android.design.ProjectColors
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.ProjectView

/** What removing a repository takes with it, said before it happens. */
internal fun removeProjectWarning(name: String, checkouts: Int, sessions: Int): String {
    val where = if (checkouts == 1) "" else " from all $checkouts devices"
    val what = when (sessions) {
        0 -> "It has no sessions."
        1 -> "Its 1 session is deleted too."
        else -> "Its $sessions sessions are deleted too."
    }
    return "Removes $name$where. $what The folder on the device isn't touched."
}

/** A Fleet project: where it is checked out, a new session there, rename and remove. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProjectSheet(model: AppModel, key: String, onDismiss: () -> Unit, onNewSession: (projectId: String) -> Unit) {
    val workspace by model.workspace.collectAsState()
    val project = remember(workspace, key) { workspace?.let(::fleetProjects)?.firstOrNull { it.key == key } }
    // Removed here or on another device: nothing left to show.
    LaunchedEffect(project == null) { if (project == null) onDismiss() }
    if (project == null) return
    var renaming by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    val checkouts = project.projects.sortedWith(compareByDescending<ProjectView> { it.deviceOnline }.thenBy { it.deviceName.orEmpty().lowercase() })
    val ids = checkouts.map { it.id }
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet, containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
        LazyColumn(contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(ListItemDefaults.SegmentedGap)) {
            item("title") {
                val tone = ProjectColors.color(project.colorIndex, LocalDarkTheme.current)
                Row(Modifier.padding(start = 8.dp, bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier.size(48.dp).clip(RoundedCornerShape(16.dp)).background(tone.copy(alpha = if (LocalDarkTheme.current) 0.2f else 0.14f)),
                        contentAlignment = Alignment.Center,
                    ) { ZIcon(ZIcons.Folder, null, Modifier.size(24.dp), tint = tone) }
                    Spacer(Modifier.width(16.dp))
                    Column(Modifier.weight(1f)) {
                        Text(project.name, style = MaterialTheme.typography.headlineSmallEmphasized, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            listOfNotNull(
                                "${project.sessions} session${if (project.sessions == 1) "" else "s"}",
                                if (project.openPullRequests > 0) "${project.openPullRequests} open pull request${if (project.openPullRequests == 1) "" else "s"}" else null,
                            ).joinToString(" · "),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
            item("h-checkouts") {
                Text(
                    if (checkouts.size == 1) "Checked out on" else "Checked out on ${checkouts.size} devices",
                    style = MaterialTheme.typography.titleSmallEmphasized,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(start = 12.dp, bottom = 6.dp),
                )
            }
            checkouts.forEachIndexed { i, p ->
                item("c-${p.id}") { CheckoutRow(p, workspace?.devices?.firstOrNull { it.id == p.deviceId }, i, checkouts.size) { onNewSession(p.id) } }
            }
            item("actions") {
                Row(Modifier.fillMaxWidth().padding(top = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val start = checkouts.firstOrNull { it.deviceOnline } ?: checkouts.first()
                    Button(onClick = { onNewSession(start.id) }, modifier = Modifier.weight(1f)) {
                        ZIcon(ZIcons.NewSession, null, Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text("New session", maxLines = 1)
                    }
                    OutlinedButton(onClick = { renaming = true }) { Text("Rename", maxLines = 1) }
                    OutlinedButton(onClick = { removing = true }) { Text("Remove", color = MaterialTheme.colorScheme.error, maxLines = 1) }
                }
            }
            item("note") {
                Text(
                    "Tap a device to start a session there.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = 8.dp, top = 12.dp),
                )
            }
        }
    }
    if (renaming) {
        TextPromptDialog("Rename project", project.name, "Rename", ZIcons.Rename, onDismiss = { renaming = false }) { name ->
            renaming = false
            model.renameProject(ids, name)
        }
    }
    if (removing) {
        AlertDialog(
            onDismissRequest = { removing = false },
            icon = { ZIcon(ZIcons.Delete, null) },
            title = { Text("Remove ${project.name}?") },
            text = { Text(removeProjectWarning(project.name, checkouts.size, project.projects.sumOf { it.sessions.size })) },
            confirmButton = {
                TextButton(onClick = {
                    removing = false
                    model.deleteProject(ids)
                    onDismiss()
                }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { removing = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun CheckoutRow(p: ProjectView, device: uniffi.zeron_core.DeviceView?, index: Int, count: Int, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    SegmentedListItem(
        onClick = onClick,
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
        modifier = Modifier.alpha(if (p.deviceOnline) 1f else 0.62f),
        leadingContent = {
            Box(Modifier.size(40.dp).clip(RoundedCornerShape(14.dp)).background(chipContainer()), contentAlignment = Alignment.Center) {
                ZIcon(if (p.isCloud) ZIcons.Cloud else device?.let(::deviceIcon) ?: ZIcons.Laptop, null, Modifier.size(22.dp), tint = scheme.onSurfaceVariant)
            }
        },
        supportingContent = { Text(p.githubRepo?.takeIf { p.isCloud } ?: p.path, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        trailingContent = { ZIcon(ZIcons.NewSession, "New session", Modifier.size(20.dp), tint = scheme.primary) },
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(p.deviceName ?: if (p.isCloud) "Cloud" else "Device", style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Spacer(Modifier.width(8.dp))
            Box(Modifier.size(9.dp).clip(CircleShape).background(if (p.deviceOnline) successColor() else scheme.outlineVariant))
        }
    }
}
