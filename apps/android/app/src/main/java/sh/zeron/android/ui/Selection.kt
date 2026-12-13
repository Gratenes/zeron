package sh.zeron.android.ui

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons

/**
 * Select mode for a list of sessions: a long press selects a row, then taps add or remove rows.
 * Rows never swipe; their actions act on the selection from [SelectionBar].
 */
@Stable
class SelectionState {
    var active by mutableStateOf(false)
        private set
    var ids by mutableStateOf<Set<String>>(emptySet())
        private set

    val count: Int get() = ids.size

    operator fun contains(id: String) = id in ids

    /** Select mode with nothing picked yet (the list menu's Select). */
    fun start() {
        active = true
    }

    /** A long press: select mode, with [id] picked. */
    fun begin(id: String) {
        active = true
        ids = ids + id
    }

    /** Adds or removes [id]; removing the last one leaves select mode. */
    fun toggle(id: String) {
        ids = if (id in ids) ids - id else ids + id
        if (ids.isEmpty()) active = false
    }

    /** Picks all of [group], or drops them all when every one is picked already. */
    fun toggleAll(group: Collection<String>) {
        ids = if (ids.containsAll(group)) ids - group.toSet() else ids + group
        if (ids.isEmpty()) active = false
    }

    /** Drops picks that are no longer listed (archived or deleted elsewhere). */
    fun retain(listed: Set<String>) {
        if (ids.any { it !in listed }) ids = ids.filter { it in listed }.toSet()
    }

    fun clear() {
        active = false
        ids = emptySet()
    }
}

@Composable
fun rememberSelection() = remember { SelectionState() }

class BarAction(val label: String, @DrawableRes val icon: Int, val enabled: Boolean = true, val onClick: () -> Unit)

/**
 * Stands in for a list's search bar while [state] is active: close, the count, icon actions and an
 * overflow menu. Back leaves select mode too.
 */
@Composable
fun SelectionBar(state: SelectionState, actions: List<BarAction>, menu: List<MenuAction>, modifier: Modifier = Modifier) {
    BackHandler(state.active) { state.clear() }
    var open by remember { mutableStateOf(false) }
    Surface(
        shape = CircleShape,
        color = MaterialTheme.colorScheme.primaryContainer,
        contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
        modifier = modifier
            .statusBarsPadding()
            .padding(start = 16.dp, end = 16.dp, top = 8.dp)
            .fillMaxWidth()
            .height(56.dp),
    ) {
        Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = state::clear) { ZIcon(ZIcons.Close, "Leave select mode", Modifier.size(22.dp)) }
            Text(
                if (state.count == 0) "Select sessions" else "${state.count} selected",
                style = MaterialTheme.typography.titleMediumEmphasized,
                modifier = Modifier.weight(1f).padding(start = 4.dp).semantics { liveRegion = LiveRegionMode.Polite },
                maxLines = 1,
            )
            for (a in actions) {
                IconButton(onClick = a.onClick, enabled = a.enabled && state.count > 0) { ZIcon(a.icon, a.label, Modifier.size(22.dp)) }
            }
            if (menu.isNotEmpty()) {
                Box {
                    IconButton(onClick = { open = true }, enabled = state.count > 0) { ZIcon(ZIcons.More, "More actions", Modifier.size(22.dp)) }
                    ActionMenu(open, { open = false }, menu)
                }
            }
        }
    }
}
