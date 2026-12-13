package sh.zeron.android.ui

import android.view.HapticFeedbackConstants
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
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
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import sh.zeron.android.core.AppModel
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.ChatIndicator
import uniffi.zeron_core.SessionRow
import uniffi.zeron_core.WorkspaceSnapshot
import java.time.DayOfWeek
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters

/** What the Inbox lists, all from the rows themselves (snoozes live in the workspace, on every device). */
internal data class InboxBuckets(
    val needsYou: List<SessionRow>,
    val failed: List<SessionRow>,
    val finished: List<SessionRow>,
    val snoozed: List<SessionRow>,
    val working: Int,
) {
    val waiting: Int get() = needsYou.size + failed.size + finished.size
}

/** [heldSeen]: marked read with the Undo still showing; they already count as read. */
internal fun inboxBuckets(rows: List<SessionRow>, heldSeen: Set<String> = emptySet()): InboxBuckets {
    val live = rows.filter { !it.archived }
    val awake = live.filter { it.sleepUntilMs == null }
    return InboxBuckets(
        needsYou = awake.filter { it.indicator == ChatIndicator.AWAITING_INPUT },
        failed = awake.filter { it.indicator == ChatIndicator.ERRORED || it.sendState == uniffi.zeron_core.SendState.FAILED },
        finished = awake.filter {
            it.unseen && it.id !in heldSeen && (it.indicator == ChatIndicator.COMPLETED || it.indicator == ChatIndicator.IDLE) &&
                it.sendState != uniffi.zeron_core.SendState.FAILED
        },
        snoozed = live.filter { it.sleepUntilMs != null }.sortedBy { it.sleepUntilMs },
        working = awake.count { it.indicator == ChatIndicator.WORKING || it.indicator == ChatIndicator.WAITING },
    )
}

internal fun inboxBuckets(ws: WorkspaceSnapshot?, heldSeen: Set<String> = emptySet()): InboxBuckets =
    inboxBuckets(ws?.let(::frontRows).orEmpty(), heldSeen)

internal fun inboxSummary(b: InboxBuckets): String = listOfNotNull(
    "${b.needsYou.size} need${if (b.needsYou.size == 1) "s" else ""} you",
    if (b.working > 0) "${b.working} working" else null,
    if (b.snoozed.isNotEmpty()) "${b.snoozed.size} snoozed" else null,
).joinToString(" · ")

internal data class SnoozePreset(val title: String, val detail: String, val untilMs: Long)

/** Snooze times, as on iOS: in an hour, in 3 hours, this evening, tomorrow and next week at 9. */
internal fun snoozePresets(now: ZonedDateTime): List<SnoozePreset> {
    val time = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
    val day = DateTimeFormatter.ofPattern("EEE")
    val today = now.truncatedTo(ChronoUnit.DAYS)
    fun preset(title: String, at: ZonedDateTime, namesDay: Boolean): SnoozePreset? {
        if (!at.isAfter(now)) return null
        val sameDay = at.toLocalDate() == now.toLocalDate()
        val detail = if (namesDay || sameDay) at.format(time) else "${at.format(day)} ${at.format(time)}"
        return SnoozePreset(title, detail, at.toInstant().toEpochMilli())
    }
    val nextMonday = today.with(TemporalAdjusters.next(DayOfWeek.MONDAY)).withHour(9)
    return listOfNotNull(
        preset("In 1 hour", now.plusHours(1), false),
        preset("In 3 hours", now.plusHours(3), false),
        preset("This evening", today.withHour(18), true),
        preset("Tomorrow", today.plusDays(1).withHour(9), true),
        preset("Next week", nextMonday, false),
    ).sortedBy { it.untilMs }.distinctBy { it.untilMs / 60_000 }
}

/** "3h", "20m", "2d": how long until a snoozed chat wakes. */
internal fun wakesIn(untilMs: Long, nowMs: Long): String {
    val left = maxOf(0L, untilMs - nowMs) / 1000.0
    return when {
        left < 3600 -> "${maxOf(1, kotlin.math.ceil(left / 60).toInt())}m"
        left < 86_400 -> "${kotlin.math.ceil(left / 3600).toInt()}h"
        else -> "${kotlin.math.ceil(left / 86_400).toInt()}d"
    }
}

private enum class InboxFilter(val label: String) { All("All"), NeedsYou("Needs you"), Finished("Finished"), Failed("Failed"), Snoozed("Snoozed") }

@Composable
fun InboxScreen(model: AppModel, onOpen: (String) -> Unit, bottomPadding: androidx.compose.ui.unit.Dp = 112.dp) {
    val workspace by model.workspace.collectAsState()
    val heldSeen by model.heldSeenIds.collectAsState()
    val b = remember(workspace, heldSeen) { inboxBuckets(workspace, heldSeen) }
    var filter by rememberSaveable { mutableStateOf(InboxFilter.All) }
    val selection = rememberSelection()
    LaunchedEffect(b.finished) { selection.retain(b.finished.map { it.id }.toSet()) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(30_000)
            now = System.currentTimeMillis()
        }
    }
    fun shows(f: InboxFilter) = filter == InboxFilter.All || filter == f
    val list = rememberLazyListState()
    Box(Modifier.fillMaxSize()) {
        LazyColumn(
            state = list,
            contentPadding = PaddingValues(top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + if (selection.active) 72.dp else 8.dp, bottom = bottomPadding),
            modifier = Modifier.fillMaxSize(),
        ) {
            if (!selection.active) item("header") { ScreenHeader("Inbox", inboxSummary(b)) }
            item("filters") {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    for (f in InboxFilter.entries) {
                        Pill(
                            f.label,
                            filter == f,
                            onClick = { filter = f },
                            count = when (f) {
                                InboxFilter.All -> null
                                InboxFilter.NeedsYou -> b.needsYou.size
                                InboxFilter.Finished -> b.finished.size
                                InboxFilter.Failed -> b.failed.size
                                InboxFilter.Snoozed -> b.snoozed.size
                            },
                        )
                    }
                }
            }
            if (shows(InboxFilter.NeedsYou) && b.needsYou.isNotEmpty()) {
                sectionHeader("needs", "Waiting on you", b.needsYou.size)
                itemsIndexed(b.needsYou, key = { _, r -> "needs/${r.id}" }) { i, row ->
                    Box(Modifier.animateItem().padding(horizontal = 16.dp).padding(bottom = ListItemDefaults.SegmentedGap)) {
                        NeedsYouCard(model, row, i, b.needsYou.size, onOpen)
                    }
                }
            }
            if (shows(InboxFilter.Failed) && b.failed.isNotEmpty()) {
                sectionHeader("failed", "Failed", b.failed.size)
                itemsIndexed(b.failed, key = { _, r -> "failed/${r.id}" }) { i, row ->
                    Box(Modifier.animateItem().padding(horizontal = 16.dp).padding(bottom = ListItemDefaults.SegmentedGap)) {
                        FailedCard(model, row, i, b.failed.size, onOpen)
                    }
                }
            }
            if (shows(InboxFilter.Finished) && b.finished.isNotEmpty()) {
                sectionHeader("finished", "Finished", b.finished.size) {
                    if (selection.active) {
                        TextButton(onClick = { selection.toggleAll(b.finished.map { it.id }) }) { Text("Select all") }
                    } else {
                        TextButton(onClick = { selection.start() }) { Text("Select") }
                        TextButton(onClick = { model.markSeenWithUndo(b.finished.map { it.id }) }) { Text("Mark all read") }
                    }
                }
                itemsIndexed(b.finished, key = { _, r -> "finished/${r.id}" }) { i, row ->
                    Box(Modifier.animateItem().padding(horizontal = 16.dp).padding(bottom = ListItemDefaults.SegmentedGap)) {
                        InboxRow(
                            row, i, b.finished.size,
                            selected = if (selection.active) row.id in selection else null,
                            onClick = { if (selection.active) selection.toggle(row.id) else onOpen(row.id) },
                            onLongClick = { selection.begin(row.id) },
                            trailing = { StatusLabel(row) },
                        )
                    }
                }
            }
            if (shows(InboxFilter.Snoozed) && b.snoozed.isNotEmpty()) {
                sectionHeader("snoozed", "Snoozed", b.snoozed.size)
                itemsIndexed(b.snoozed, key = { _, r -> "snoozed/${r.id}" }) { i, row ->
                    Box(Modifier.animateItem().padding(horizontal = 16.dp).padding(bottom = ListItemDefaults.SegmentedGap)) {
                        InboxRow(
                            row, i, b.snoozed.size,
                            onClick = { onOpen(row.id) },
                            trailing = {
                                Column(horizontalAlignment = Alignment.End) {
                                    Text("Wakes in ${wakesIn(row.sleepUntilMs ?: now, now)}", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.outline)
                                    TextButton(onClick = { model.wake(listOf(row.id)) }) { Text("Wake") }
                                }
                            },
                        )
                    }
                }
            }
            val empty = when (filter) {
                InboxFilter.All -> b.waiting == 0 && b.snoozed.isEmpty()
                InboxFilter.NeedsYou -> b.needsYou.isEmpty()
                InboxFilter.Finished -> b.finished.isEmpty()
                InboxFilter.Failed -> b.failed.isEmpty()
                InboxFilter.Snoozed -> b.snoozed.isEmpty()
            }
            if (empty) item("empty") { InboxEmpty(filter) }
        }
        StatusBarScrim(list)
        if (selection.active) {
            SelectionBar(
                selection,
                actions = listOf(
                    BarAction("Mark read", ZIcons.Check) {
                        model.markSeenWithUndo(selection.ids.toList())
                        selection.clear()
                    },
                    BarAction("Archive", ZIcons.Archive) {
                        model.archive(selection.ids.toList())
                        selection.clear()
                    },
                ),
                menu = emptyList(),
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

@Composable
private fun InboxEmpty(filter: InboxFilter) {
    Column(Modifier.fillMaxWidth().padding(48.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        ZIcon(ZIcons.Inbox, null, Modifier.size(40.dp), tint = MaterialTheme.colorScheme.outline)
        Spacer(Modifier.height(12.dp))
        Text(
            when (filter) {
                InboxFilter.All -> "All caught up"
                InboxFilter.NeedsYou -> "Nothing needs you"
                InboxFilter.Finished -> "Nothing new has finished"
                InboxFilter.Failed -> "Nothing has failed"
                InboxFilter.Snoozed -> "Nothing snoozed"
            },
            style = MaterialTheme.typography.titleLarge,
        )
    }
}

private fun LazyListScope.sectionHeader(key: String, title: String, count: Int, actions: (@Composable () -> Unit)? = null) {
    item("h-$key") {
        Row(
            Modifier.fillMaxWidth().animateItem().padding(start = 28.dp, end = 12.dp, top = 16.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(title, style = MaterialTheme.typography.titleSmallEmphasized, color = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.width(8.dp))
            Text("$count", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
            actions?.invoke()
        }
    }
}

/** "zeron · MacBook Pro · 2m" under an Inbox row's title. */
@Composable
private fun InboxSubline(row: SessionRow, extra: String? = null) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(verticalAlignment = Alignment.CenterVertically) {
        row.project?.let {
            ProjectTile(it.name, it.colorIndex.toInt(), 16.dp)
            Spacer(Modifier.width(6.dp))
        }
        Text(
            listOfNotNull(row.project?.name, row.deviceName, row.timeLabel.ifEmpty { null }, extra).joinToString(" · "),
            style = MaterialTheme.typography.bodyMedium,
            color = muted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun InboxRow(
    row: SessionRow,
    index: Int,
    count: Int,
    selected: Boolean? = null,
    onClick: () -> Unit,
    onLongClick: (() -> Unit)? = null,
    trailing: @Composable () -> Unit,
) {
    SegmentedListItem(
        onClick = onClick,
        onLongClick = onLongClick,
        shapes = segmentedShapes(index, count),
        colors = ListItemDefaults.segmentedColors(containerColor = if (selected == true) MaterialTheme.colorScheme.secondaryContainer else cardColor()),
        leadingContent = { if (selected != null) SelectTile(selected) else HarnessTile(row) },
        supportingContent = { InboxSubline(row) },
        trailingContent = trailing,
    ) { Text(row.title, style = if (row.unseen) MaterialTheme.typography.titleMediumEmphasized else MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
}

/** A card's title row: tile, title, where it runs, and its status. */
@Composable
private fun CardHeader(row: SessionRow, onOpen: () -> Unit, label: (@Composable () -> Unit)? = null) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).clickable(onClickLabel = "Open ${row.title}", onClick = onOpen),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        HarnessTile(row)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(row.title, style = MaterialTheme.typography.titleMediumEmphasized, maxLines = 1, overflow = TextOverflow.Ellipsis)
            InboxSubline(row)
        }
        Spacer(Modifier.width(8.dp))
        label?.invoke() ?: StatusLabel(row)
    }
}

/** Three buttons fit one row on a narrow phone. */
private val CompactButton = androidx.compose.foundation.layout.PaddingValues(horizontal = 14.dp, vertical = 8.dp)

@Composable
private fun FailedCard(model: AppModel, row: SessionRow, index: Int, count: Int, onOpen: (String) -> Unit) {
    var snoozing by remember { mutableStateOf(false) }
    Surface(shape = segmentedShapes(index, count).shape, color = cardColor(), modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            CardHeader(row, { onOpen(row.id) })
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Box {
                    FilledTonalButton(onClick = { snoozing = true }, contentPadding = CompactButton) {
                        ZIcon(ZIcons.Snooze, null, Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Snooze", maxLines = 1)
                    }
                    SnoozeMenu(snoozing, { snoozing = false }) { p -> model.sleep(listOf(row.id), p.untilMs, p.detail) }
                }
                FilledTonalButton(onClick = { model.archive(row.id) }, contentPadding = CompactButton) {
                    ZIcon(ZIcons.Archive, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Archive", maxLines = 1)
                }
                Spacer(Modifier.weight(1f))
                OutlinedButton(onClick = { model.retry(row.id) }, contentPadding = CompactButton) {
                    ZIcon(ZIcons.Refresh, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Retry", maxLines = 1)
                }
            }
        }
    }
}

@Composable
internal fun SnoozeMenu(open: Boolean, onDismiss: () -> Unit, onPick: (SnoozePreset) -> Unit) {
    val presets = remember(open) { snoozePresets(ZonedDateTime.ofInstant(Instant.now(), ZoneId.systemDefault())) }
    ChoiceMenu(
        open,
        onDismiss,
        listOf(MenuSection("Snooze until", presets.map { p -> MenuChoice(p.title, false, p.detail) { onPick(p) } })),
    )
}

/**
 * A chat waiting on you, answered in place: an approval shows its command with Deny and Allow, a
 * short question its options. Holds the chat's session open only while the card is on screen.
 */
@Composable
fun NeedsYouCard(model: AppModel, row: SessionRow, index: Int, count: Int, onOpen: (String) -> Unit, label: (@Composable () -> Unit)? = null) {
    val ask = rememberChildAsks(model, listOf(row.id))[row.id]
    var snoozing by remember { mutableStateOf(false) }
    Surface(shape = segmentedShapes(index, count).shape, color = cardColor(), modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            CardHeader(row, { onOpen(row.id) }, label)
            InlineAnswer(ask, row, onOpen = { onOpen(row.id) }) {
                Box {
                    TextButton(onClick = { snoozing = true }) { Text("Snooze") }
                    SnoozeMenu(snoozing, { snoozing = false }) { p -> model.sleep(listOf(row.id), p.untilMs, p.detail) }
                }
            }
        }
    }
}

private const val HOLD_MS = 4_000L

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun InlineAnswer(ask: ChildAsk?, row: SessionRow, onOpen: () -> Unit, more: @Composable () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val view = LocalView.current
    val input = ask?.input
    var held by remember(input?.requestId) { mutableStateOf<String?>(null) }
    LaunchedEffect(held) {
        if (held == null) return@LaunchedEffect
        delay(HOLD_MS)
        held = null
    }
    fun answer(questionId: String, label: String) {
        if (held != null || ask == null) return
        held = label
        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        if (!ask.answer(questionId, label)) {
            held = null
            view.performHapticFeedback(HapticFeedbackConstants.REJECT)
        }
    }
    val q = input?.questions?.firstOrNull()
    when {
        input == null || q == null -> {
            Text(
                when {
                    row.childAsks -> "One of its agents is asking you something."
                    row.waitingOn.isNotEmpty() -> waitingLine(row) ?: "It's waiting on you."
                    else -> "It's waiting on you."
                },
                style = MaterialTheme.typography.bodyMedium,
                color = scheme.onSurfaceVariant,
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
                more()
                Button(onClick = onOpen) { Text("Open") }
            }
        }
        input.isApproval -> {
            val command = askCommand(q.question)
            Text("${row.harnessLabel ?: "The agent"} wants to run:", style = MaterialTheme.typography.bodyMedium)
            if (command != null) {
                Surface(shape = RoundedCornerShape(12.dp), color = chipContainer(), modifier = Modifier.fillMaxWidth()) {
                    Text(
                        command,
                        fontFamily = sh.zeron.android.design.GeistMono,
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 4,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                    )
                }
            } else {
                Text(q.question, style = MaterialTheme.typography.bodyMedium, maxLines = 6, overflow = TextOverflow.Ellipsis)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilledTonalButton(onClick = { answer(q.id, "No") }, enabled = held == null || held == "No", modifier = Modifier.weight(1f)) { Busy(held == "No", "Deny") }
                Button(onClick = { answer(q.id, "Yes") }, enabled = held == null || held == "Yes", modifier = Modifier.weight(1f)) { Busy(held == "Yes", "Allow") }
            }
        }
        else -> {
            Text(q.question, style = MaterialTheme.typography.bodyLarge, maxLines = 6, overflow = TextOverflow.Ellipsis)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                if (answersInPlace(input)) {
                    q.options.forEachIndexed { i, option ->
                        OutlinedButton(onClick = { answer(q.id, option) }, enabled = held == null || held == option) { Busy(held == option, "${i + 1} · $option") }
                    }
                }
                OutlinedButton(onClick = onOpen, enabled = held == null) {
                    ZIcon(ZIcons.Rename, null, Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Reply…")
                }
            }
        }
    }
}

@Composable
private fun Busy(busy: Boolean, label: String) {
    if (busy) {
        LoadingIndicator(Modifier.size(20.dp), color = androidx.compose.material3.LocalContentColor.current)
        Spacer(Modifier.width(6.dp))
    }
    Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/** A selected or unselected tile in select mode, where the agent's mark would be. */
@Composable
fun SelectTile(selected: Boolean) {
    val scheme = MaterialTheme.colorScheme
    Box(
        Modifier
            .size(48.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(if (selected) scheme.primary else scheme.surfaceContainerHighest),
        contentAlignment = Alignment.Center,
    ) {
        if (selected) ZIcon(ZIcons.Check, null, Modifier.size(24.dp), tint = scheme.onPrimary)
    }
}
