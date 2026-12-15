package sh.zeron.android.ui

import android.view.HapticFeedbackConstants
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import sh.zeron.android.core.AppModel
import sh.zeron.android.core.CloudStore
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.McpServerInfo
import kotlin.coroutines.cancellation.CancellationException

/**
 * The MCP servers on each computer. Listed only: the engine keeps adding,
 * removing, turning off and signing in to that computer, so this page
 * says where to do those instead of offering them.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun McpServersScreen(model: AppModel, onBack: () -> Unit) {
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val workspace by model.workspace.collectAsState()
    val client by model.client.collectAsState()
    val computers = workspace?.devices.orEmpty().filter { it.isExecutionHost }
    var selected by remember { mutableStateOf(computers.firstOrNull { it.online }?.id ?: computers.firstOrNull()?.id) }
    val device = computers.firstOrNull { it.id == selected }
    val servers = remember { mutableStateMapOf<String, List<McpServerInfo>>() }
    val failed = remember { mutableStateMapOf<String, String>() }
    var refreshing by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<McpServerInfo?>(null) }

    suspend fun load(id: String, refresh: Boolean) {
        val c = client ?: return
        if (computers.firstOrNull { it.id == id }?.online != true) return
        try {
            servers[id] = c.deviceMcpServers(id, refresh)
            failed.remove(id)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            failed[id] = CloudStore.message(e)
        }
    }

    LaunchedEffect(selected, client) { selected?.let { load(it, refresh = false) } }

    PullToRefreshBox(
        isRefreshing = refreshing,
        onRefresh = {
            val id = selected ?: return@PullToRefreshBox
            refreshing = true
            scope.launch {
                load(id, refresh = true)
                refreshing = false
            }
        },
        modifier = Modifier.fillMaxSize(),
    ) {
        CloudPage("MCP servers", "Tools your agents can reach on each computer", onBack) {
            if (computers.size > 1) {
                item("devices") {
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        computers.forEach { c ->
                            Pill(c.name + if (c.online) "" else " · offline", c.id == selected, onClick = {
                                if (c.id != selected) {
                                    view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                                    selected = c.id
                                }
                            }, icon = sh.zeron.android.voice.platformIcon(c))
                        }
                    }
                }
            }
            val id = selected
            val name = device?.name ?: "this computer"
            val list = id?.let { servers[it] }
            cloudSection(
                "Servers",
                footer = "Add servers, turn them off, or sign in to them in Zeron on $name. Its agents use the connected ones.",
                key = "servers-$id",
            ) {
                when {
                    id == null -> CloudRow(0, 1, "No computers yet", "MCP servers live on a computer running Zeron.", leading = { IconTile(ZIcons.Server) })
                    device?.online != true && list == null -> CloudRow(0, 1, "$name is offline", "Its servers show when it's back.", leading = { IconTile(ZIcons.Server) })
                    list == null && failed[id] != null -> CloudRow(
                        0, 1, "Couldn't load servers", failed[id],
                        leading = { IconTile(ZIcons.Warning, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer) },
                    )
                    list == null -> CloudRow(0, 1, "Loading servers…", leading = { LoadingIndicator(Modifier.size(32.dp)) })
                    list.isEmpty() -> CloudRow(0, 1, "No MCP servers", "None are set up on $name.", leading = { IconTile(ZIcons.Server) })
                    else -> {
                        val sorted = list.sortedWith(compareBy({ mcpStatusRank(it.status) }, { it.name.lowercase() }))
                        sorted.forEachIndexed { i, s ->
                            CloudRow(
                                i, sorted.size, s.name, mcpServerDetail(s),
                                leading = { IconTile(ZIcons.Server) },
                                trailing = { StatusDot(mcpStatusTone(s.status)) },
                                onClick = { open = s },
                            )
                        }
                    }
                }
            }
        }
    }
    open?.let { ServerDialog(it, device?.name ?: "that computer") { open = null } }
}

/** One server's details, and where to change it. */
@Composable
private fun ServerDialog(s: McpServerInfo, deviceName: String, onDismiss: () -> Unit) {
    val auth = when (s.authKind) {
        "oauth" -> "Sign-in (OAuth)"
        "bearer" -> "Token"
        "headers" -> "Custom headers"
        else -> "None"
    }
    val kind = when (s.transport) {
        "stdio" -> "Runs on $deviceName"
        "sse" -> "Remote (SSE)"
        else -> "Remote (HTTP)"
    }
    val rows = listOfNotNull(
        "Status" to mcpStatusLabel(s.status, null),
        s.lastError?.takeIf { it.isNotBlank() && s.status == "error" }?.let { "Error" to it },
        s.accountLabel?.let { "Account" to it },
        "Kind" to kind,
        (s.url ?: s.command)?.let { "Address" to it },
        "Access" to auth,
    )
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        icon = { sh.zeron.android.design.ZIcon(ZIcons.Server, null) },
        title = { androidx.compose.material3.Text(s.name) },
        text = {
            androidx.compose.foundation.layout.Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                rows.forEach { (k, v) ->
                    androidx.compose.foundation.layout.Column {
                        androidx.compose.material3.Text(k, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        androidx.compose.material3.Text(v, style = MaterialTheme.typography.bodyMedium)
                    }
                }
                androidx.compose.material3.Text(
                    "To change it, open Settings → MCP in Zeron on $deviceName.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        },
        confirmButton = { androidx.compose.material3.TextButton(onClick = onDismiss) { androidx.compose.material3.Text("Done") } },
    )
}

@Composable
private fun StatusDot(tone: McpTone) {
    val color = when (tone) {
        McpTone.Good -> successColor()
        McpTone.Attention -> Color(0xFFD97706)
        McpTone.Bad -> MaterialTheme.colorScheme.error
        McpTone.Off -> MaterialTheme.colorScheme.outlineVariant
    }
    Box(Modifier.size(10.dp).clip(CircleShape).background(color))
}

internal enum class McpTone { Good, Attention, Bad, Off }

internal fun mcpStatusTone(status: String): McpTone = when (status) {
    "connected" -> McpTone.Good
    "needsAuth", "authorizing", "reauthRequired" -> McpTone.Attention
    "error" -> McpTone.Bad
    else -> McpTone.Off
}

/** Servers needing something first, then working ones, then those turned off. */
internal fun mcpStatusRank(status: String): Int = when (mcpStatusTone(status)) {
    McpTone.Bad -> 0
    McpTone.Attention -> 1
    McpTone.Good -> 2
    McpTone.Off -> 3
}

internal fun mcpStatusLabel(status: String, lastError: String?): String = when (status) {
    "connected" -> "Connected"
    "needsAuth" -> "Needs sign-in"
    "authorizing" -> "Signing in…"
    "reauthRequired" -> "Sign in again"
    "error" -> lastError?.takeIf { it.isNotBlank() } ?: "Error"
    "disabled" -> "Off"
    else -> status
}

/** "Connected · acme · mcp.linear.app": status, the account it's signed in as, and where it is. */
internal fun mcpServerDetail(s: McpServerInfo): String {
    val where = s.url?.removePrefix("https://")?.removePrefix("http://")?.trimEnd('/')
        ?: s.command?.let { "Runs $it" }
    return listOfNotNull(mcpStatusLabel(s.status, s.lastError), s.accountLabel, where).joinToString(" · ")
}
