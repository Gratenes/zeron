package sh.zeron.android.ui

import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.AccessMode
import uniffi.zeron_core.CoreClient
import uniffi.zeron_core.HarnessInfo

/** The chip's short name for an access mode. */
internal fun accessLabel(mode: AccessMode): String = when (mode) {
    AccessMode.SUPERVISED -> "Ask first"
    AccessMode.AUTO_ACCEPT_EDITS -> "Accept edits"
    AccessMode.AUTO -> "Auto"
    AccessMode.FULL_ACCESS -> "Full access"
}

/** What the agent does in [mode], as New session's Access row says it. */
internal fun accessTitle(mode: AccessMode): String = when (mode) {
    AccessMode.SUPERVISED -> "Ask before running commands"
    AccessMode.AUTO_ACCEPT_EDITS -> "Apply edits, ask for the rest"
    AccessMode.AUTO -> "Approve safe actions, ask for risky ones"
    AccessMode.FULL_ACCESS -> "Run without asking"
}

internal fun accessDetail(mode: AccessMode): String = when (mode) {
    AccessMode.SUPERVISED -> "Ask before commands and file changes."
    AccessMode.AUTO_ACCEPT_EDITS -> "Apply edits, ask before other actions."
    AccessMode.AUTO -> "The agent's reviewer approves safe actions; risky ones ask."
    AccessMode.FULL_ACCESS -> "Run commands and edits without asking."
}

/** The engine's default for a chat that never chose one. */
internal val DEFAULT_ACCESS = AccessMode.FULL_ACCESS

/**
 * The mode a harness actually runs for [wanted], as the engine resolves it (`AccessMode::honored_by`):
 * Auto falls back to accept-edits or ask-first; those two use Auto when only it is offered.
 */
internal fun honoredAccess(wanted: AccessMode, modes: List<AccessMode>): AccessMode = when {
    modes.isEmpty() || wanted in modes -> wanted
    wanted == AccessMode.AUTO -> listOf(AccessMode.AUTO_ACCEPT_EDITS, AccessMode.SUPERVISED).firstOrNull { it in modes } ?: AccessMode.FULL_ACCESS
    (wanted == AccessMode.SUPERVISED || wanted == AccessMode.AUTO_ACCEPT_EDITS) && AccessMode.AUTO in modes -> AccessMode.AUTO
    else -> AccessMode.FULL_ACCESS
}

/** Harnesses per device, so a chip doesn't ask the engine on every recomposition. */
internal object HarnessCatalog {
    private val cache = HashMap<String, List<HarnessInfo>>()

    fun cached(deviceId: String): List<HarnessInfo>? = cache[deviceId]

    fun remember(deviceId: String, list: List<HarnessInfo>) {
        if (list.isNotEmpty()) cache[deviceId] = list
    }

    suspend fun load(client: CoreClient, deviceId: String): List<HarnessInfo> =
        cache[deviceId] ?: runCatching { client.listHarnesses(deviceId) }.getOrNull().orEmpty().also { remember(deviceId, it) }
}

/**
 * Access and plan mode for a chat or a new one. Hidden when the harness offers no choice
 * (an engine that predates access modes, or a harness that only runs with full access).
 */
@Composable
internal fun AccessChip(
    access: AccessMode,
    plan: Boolean,
    harness: HarnessInfo?,
    onAccess: (AccessMode) -> Unit,
    onPlan: (Boolean) -> Unit,
) {
    val modes = harness?.accessModes.orEmpty()
    val planOffered = harness?.supportsPlan == true
    if (modes.size < 2 && !planOffered) return
    val shown = honoredAccess(access, modes)
    var open by remember { mutableStateOf(false) }
    val label = if (plan) "Plan · ${accessLabel(shown)}" else accessLabel(shown)
    ContextChip(
        label,
        leading = { ZIcon(ZIcons.Shield, null, Modifier.size(16.dp)) },
        onClick = { open = true },
        tint = if (shown == AccessMode.FULL_ACCESS && modes.size > 1) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
    ) {
        ChoiceMenu(
            open,
            { open = false },
            listOfNotNull(
                if (modes.size > 1) MenuSection("Access", modes.map { m -> MenuChoice(accessLabel(m), m == shown, accessDetail(m)) { onAccess(m) } }) else null,
                if (planOffered) MenuSection("Before it acts", listOf(
                    MenuChoice("Plan first", plan, "Writes a plan and waits for your go-ahead.") { onPlan(!plan) },
                )) else null,
            ),
        )
    }
}
