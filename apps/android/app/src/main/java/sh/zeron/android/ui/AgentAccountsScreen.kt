package sh.zeron.android.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.view.HapticFeedbackConstants
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import sh.zeron.android.core.AppModel
import sh.zeron.android.core.BrowserReturns
import sh.zeron.android.core.CloudStore
import sh.zeron.android.core.signInToCloud
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.CoreException
import uniffi.zeron_core.DeviceAccountInfo
import uniffi.zeron_core.LoginOptionInfo
import uniffi.zeron_core.UsageWindowInfo
import uniffi.zeron_core.agentKeyOptions
import uniffi.zeron_core.agentKeyTakesBaseUrl
import uniffi.zeron_core.agentLoginRules
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import kotlin.coroutines.cancellation.CancellationException

private data class Account(
    val id: String,
    val title: String,
    val detail: String?,
    val usage: List<UsageWindowInfo>,
    val note: String?,
    val active: Boolean,
    val switchable: Boolean,
    val isKey: Boolean,
    val cloudProvider: String?,
    /** While its agent's chats take turns: "Next", "2 chats", … */
    val marks: String? = null,
)

private data class SignInState(val option: String, val message: String? = null)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AgentAccountsScreen(model: AppModel, target: AccountsTarget, signIn: Boolean, onBack: () -> Unit) {
    val context = LocalContext.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val client by model.client.collectAsState()
    val cloud = model.cloud
    val rules = remember(target.harness) { agentLoginRules(target.harness) }
    // API keys the computer's agent can use (none for agents that only sign in).
    val keyOptions = remember(target.harness) { if (target is AccountsTarget.Device) agentKeyOptions(target.harness) else emptyList() }
    var renaming by remember { mutableStateOf<Account?>(null) }
    val deviceName = when (target) {
        is AccountsTarget.Cloud -> "Cloud"
        is AccountsTarget.Device -> target.name
    }
    val title = when (target) {
        is AccountsTarget.Cloud -> target.agent.name
        is AccountsTarget.Device -> rules.name.ifEmpty { target.label }
    }

    // Shared with the composer's usage pill: a switch here shows there, and the reverse.
    val deviceAccounts: List<DeviceAccountInfo>? = (target as? AccountsTarget.Device)?.let { t -> client?.let { DeviceAccountsCache.get(it, t.deviceId) } }
    fun keep(list: List<DeviceAccountInfo>) {
        val t = target as? AccountsTarget.Device ?: return
        client?.let { DeviceAccountsCache.put(it, t.deviceId, list) }
    }
    var loadError by remember { mutableStateOf<String?>(null) }
    var refreshing by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf<String?>(null) }
    var signing by remember { mutableStateOf<SignInState?>(null) }
    var signJob by remember { mutableStateOf<Job?>(null) }
    var askKey by remember { mutableStateOf(false) }
    var codeRequest by remember { mutableStateOf<CompletableDeferred<String?>?>(null) }
    var removing by remember { mutableStateOf<Account?>(null) }
    var rotating by remember { mutableStateOf(false) }

    /** The computer's list (what it has first, on a first visit), then with usage probed now. */
    suspend fun load(explicit: Boolean = false) {
        when (target) {
            is AccountsTarget.Cloud -> cloud.refreshAccounts()
            is AccountsTarget.Device -> {
                val c = client ?: return
                refreshing = true
                try {
                    if (DeviceAccountsCache.get(c, target.deviceId) == null) DeviceAccountsCache.load(c, target.deviceId, force = false)
                    loadError = null
                    DeviceAccountsCache.load(c, target.deviceId, force = true, explicit = explicit)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    loadError = CloudStore.message(e)
                } finally {
                    refreshing = false
                }
            }
        }
    }
    LaunchedEffect(target, client) { load() }

    val accounts: List<Account> = when (target) {
        is AccountsTarget.Cloud -> {
            val agent = target.agent
            val logins = cloud.accounts[agent.login].orEmpty().map { a ->
                val key = "${agent.login}:${a.slot}"
                val usage = cloud.usage[key]
                Account(
                    id = key,
                    title = sh.zeron.android.core.privateText(a.email) ?: a.displayName ?: "${agent.name} account",
                    detail = listOfNotNull(usage?.plan ?: a.plan, a.organization).joinToString(" · ").ifEmpty { null },
                    usage = usage?.windows.orEmpty(),
                    note = if (a.needsReconnect) "Sign in again" else if (usage?.windows?.isNotEmpty() == true) null else cloud.usageErrors[key],
                    active = a.active, switchable = true, isKey = false, cloudProvider = agent.login,
                )
            }
            val keys = cloud.accounts[agent.key].orEmpty().map { a ->
                Account("${agent.key}:${a.slot}", agent.keyName, null, emptyList(), null, a.active, true, true, agent.key)
            }
            logins + keys
        }
        is AccountsTarget.Device -> deviceAccounts.orEmpty().filter { it.harness == target.harness }.map { a ->
            val option = if (a.apiKey) {
                // A key says whose it is: "OpenRouter API key".
                a.provider?.let { p -> keyOptions.firstOrNull { it.provider == p }?.label?.let { "$it API key" } }
            } else {
                a.provider?.let { p -> if (rules.options.size > 1) rules.options.firstOrNull { it.provider == p }?.label else null }
            }
            Account(
                id = a.id,
                title = deviceAccountTitle(a),
                detail = listOfNotNull(a.planLabel, a.organization, option).joinToString(" · ").ifEmpty { null },
                usage = if (rules.reportsUsage) a.usage else emptyList(),
                // A rotation skip says why the account sits out; it beats the usage reason.
                note = rotationSkipNote(a) ?: a.usageError,
                active = a.active,
                switchable = a.switchable && rules.switches,
                isKey = a.apiKey,
                cloudProvider = null,
                marks = rotationMarks(a),
            )
        }
    }

    val addRows: List<Pair<String, LoginOptionInfo?>> = buildList {
        if (accounts.isEmpty() || !rules.keepsOneLogin) {
            rules.options.forEach { add((if (accounts.isEmpty()) it.firstTitle else it.moreTitle) to it) }
        }
        if (target is AccountsTarget.Cloud) add("Add ${target.agent.keyName}" to null)
        if (target is AccountsTarget.Device && keyOptions.isNotEmpty()) add((if (keyOptions.size == 1) "Add ${keyOptions[0].label} API key" else "Add API key") to null)
    }

    fun cloudAccount(a: Account) = a.cloudProvider?.let { p -> cloud.accounts[p]?.firstOrNull { "$p:${it.slot}" == a.id } }

    fun run(key: String, work: suspend () -> Unit) {
        if (busy != null) return
        busy = key
        scope.launch {
            try {
                work()
                view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                model.toast(CloudStore.message(e))
            } finally {
                busy = null
            }
        }
    }

    fun activate(a: Account) {
        if (a.active || !a.switchable) return
        val c = client ?: return
        run(a.id) {
            when (target) {
                is AccountsTarget.Cloud -> { cloudAccount(a)?.let { cloud.activate(it, a.cloudProvider!!) } }
                is AccountsTarget.Device -> keep(c.deviceActivateAccount(target.deviceId, target.harness, a.id))
            }
        }
    }

    /** The agent's rotation on this computer, read off its accounts (every row carries it). */
    val mine = (target as? AccountsTarget.Device)?.let { t -> deviceAccounts.orEmpty().filter { it.harness == t.harness } }.orEmpty()
    val rotationOn = mine.any { it.rotationEnabled }
    val rotationActive = mine.any { it.rotationActive }
    val rotationSupported = mine.any { it.rotationSupported }
    // API keys never take turns.
    val usableCount = mine.count { it.switchable && !it.apiKey }
    // Already on, it can always go off; otherwise it needs support and two accounts.
    val rotationFlippable = rotationOn || (rotationSupported && usableCount >= 2)
    // Why it can't be turned on, or why an enabled rotation isn't in effect yet.
    val rotationCaption = if (!rotationFlippable || (rotationOn && !rotationActive)) {
        mine.firstNotNullOfOrNull { it.rotationNote } ?: if (rotationSupported) "Add a second account to take turns." else "This agent can't run chats on separate accounts yet."
    } else {
        null
    }
    // Driven by what the computer reports (an older engine, or an agent it doesn't list, shows nothing):
    // a supported (or already on) agent with an account, or any agent with two.
    val showRotation = target is AccountsTarget.Device && mine.any { it.rotationReported } &&
        ((rotationSupported || rotationOn) && mine.isNotEmpty() || usableCount >= 2)

    fun setRotation(on: Boolean) {
        val t = target as? AccountsTarget.Device ?: return
        val c = client ?: return
        if (rotating) return
        rotating = true
        scope.launch {
            try {
                keep(c.deviceSetAccountRotation(t.deviceId, t.harness, on))
                view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                model.toast(CloudStore.message(e))
            } finally {
                rotating = false
            }
        }
    }

    fun remove(a: Account) {
        val c = client ?: return
        run(a.id) {
            when (target) {
                is AccountsTarget.Cloud -> { cloudAccount(a)?.let { cloud.remove(it, a.cloudProvider!!) } }
                is AccountsTarget.Device -> keep(c.deviceForgetAccount(target.deviceId, target.harness, a.id))
            }
        }
    }

    suspend fun askForCode(): String? {
        val request = CompletableDeferred<String?>()
        codeRequest = request
        return try {
            request.await()
        } finally {
            codeRequest = null
        }
    }

    suspend fun deviceSignIn(t: AccountsTarget.Device, option: LoginOptionInfo) {
        val c = client ?: throw CoreException.Closed()
        val done = BrowserReturns.SIGNED_IN
        val start = c.deviceLoginStart(t.deviceId, t.harness, option.provider, done)
        try {
            if (start.pasteCode) {
                model.browser.open(context, start.url)
                val code = askForCode() ?: throw CancellationException("No code")
                keep(c.deviceLoginComplete(t.deviceId, start.loginId, code))
                load()
                return
            }
            var opened = false
            if (start.url.isNotEmpty()) {
                model.browser.open(context, start.url)
                opened = true
            }
            val deadline = System.currentTimeMillis() + 10 * 60_000
            while (System.currentTimeMillis() < deadline) {
                delay(1_500)
                val poll = c.deviceLoginPoll(t.deviceId, start.loginId, done)
                when (poll.status) {
                    "done" -> {
                        load()
                        return
                    }
                    "error" -> throw IllegalStateException(poll.message ?: "The sign-in failed.")
                    else -> {
                        val url = poll.url
                        if (url != null && !opened) {
                            model.browser.open(context, url)
                            opened = true
                        }
                        poll.message?.let { note ->
                            signing = signing?.copy(message = note)
                            note.split(' ').firstOrNull { it.contains('-') && it.length >= 7 }?.let { code ->
                                context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Code", code.trim('.', ',')))
                            }
                        }
                    }
                }
            }
            throw IllegalStateException("The sign-in timed out.")
        } catch (e: Throwable) {
            runCatching { c.deviceLoginCancel(t.deviceId, start.loginId) }
            throw e
        }
    }

    fun startSignIn(option: LoginOptionInfo) {
        if (signing != null || busy != null) return
        signing = SignInState(option.provider ?: "")
        signJob = scope.launch {
            try {
                when (target) {
                    is AccountsTarget.Cloud -> model.signInToCloud(context, target.agent)
                    is AccountsTarget.Device -> deviceSignIn(target, option)
                }
                view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
            } catch (e: CancellationException) {
            } catch (e: Exception) {
                model.toast(CloudStore.message(e))
            } finally {
                signing = null
                signJob = null
            }
        }
    }

    LaunchedEffect(Unit) { if (signIn) rules.options.firstOrNull()?.let(::startSignIn) }
    DisposableEffect(Unit) { onDispose { signJob?.cancel() } }

    CloudPage(
        title, deviceName, onBack,
        actions = {
            // Plan usage moves as agents run: probe it again now.
            if (target is AccountsTarget.Device && rules.reportsUsage) {
                if (refreshing) LoadingIndicator(Modifier.size(40.dp))
                else TonalCircleButton(ZIcons.Refresh, "Refresh usage", onClick = { scope.launch { load(explicit = true) } })
            }
        },
    ) {
        val footer = listOfNotNull(
            rules.note,
            when (target) {
                is AccountsTarget.Cloud -> "Cloud sessions use the account in use. Sign-ins and keys are kept in Cloud, never on this phone."
                is AccountsTarget.Device -> "Account changes affect new sessions on ${target.name}. Signing in runs on ${target.name}; you finish in the browser here."
            },
        ).joinToString("\n\n")
        // The account in use running out before its window resets.
        val inUse = accounts.firstOrNull { it.active }
        val warning = inUse?.let { runway(it.usage, System.currentTimeMillis()) }
        if (warning != null && target is AccountsTarget.Device) {
            item("runway") {
                val ws = model.workspace.collectAsState().value
                val running = ws?.let(::frontRows).orEmpty().count {
                    it.deviceId == target.deviceId && it.harness == target.harness &&
                        (it.indicator == uniffi.zeron_core.ChatIndicator.WORKING || it.indicator == uniffi.zeron_core.ChatIndicator.WAITING)
                }
                RunwayCard(warning, inUse.title, running, Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp))
            }
        }
        cloudSection("Accounts on $deviceName", footer = footer) {
            val placeholder: Pair<String, String?>? = when {
                target is AccountsTarget.Device && deviceAccounts == null ->
                    (if (loadError == null) "Loading accounts…" else "Couldn't load accounts") to loadError
                loadError != null && accounts.isEmpty() -> "Couldn't load accounts" to loadError
                else -> null
            }
            val count = (if (placeholder != null) 1 else accounts.size) + addRows.size + (if (signing != null) 1 else 0)
            var i = 0
            if (placeholder != null) {
                val (text, detail) = placeholder
                CloudRow(
                    i++, count, text, detail,
                    leading = {
                        if (detail == null) LoadingIndicator(Modifier.size(32.dp))
                        else IconTile(ZIcons.Warning, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer)
                    },
                )
            } else {
                for (a in accounts) {
                    AccountRow(
                        a, target.harness, i++, count,
                        busy = busy == a.id,
                        activeLabel = if (rotationActive) "Default" else "In use",
                        onSwitch = { activate(a) },
                        onRemove = if (a.switchable && busy == null) ({ removing = a }) else null,
                        onRename = if (target is AccountsTarget.Device && busy == null) ({ renaming = a }) else null,
                    )
                }
            }
            val disabled = signing != null || busy != null
            for ((label, option) in addRows) {
                CloudRow(
                    i++, count, label,
                    leading = { IconTile(ZIcons.Plus, chipContainer(), MaterialTheme.colorScheme.onSurfaceVariant) },
                    trailing = {},
                    enabled = !disabled,
                    titleColor = if (disabled) MaterialTheme.colorScheme.outline else Color.Unspecified,
                    onClick = {
                        if (option == null) askKey = true else startSignIn(option)
                    },
                )
            }
            signing?.let { s ->
                val device = target is AccountsTarget.Device
                CloudRow(
                    i, count, "Finish signing in in the browser…",
                    listOfNotNull(s.message, if (device) "Tap to cancel" else null).joinToString(" · ").ifEmpty { null },
                    leading = { LoadingIndicator(Modifier.size(32.dp)) },
                    trailing = {},
                    onClick = if (device) ({ signJob?.cancel() }) else null,
                )
            }
        }
        if (showRotation) {
            cloudSection("Rotation", footer = "Accounts at their usage limit or signed out are skipped.") {
                CloudRow(
                    0, 1, "Rotate accounts across chats",
                    rotationCaption ?: "New chats take turns across your saved accounts, and a chat that hits a limit moves to the next account.",
                    trailing = {
                        if (rotating) LoadingIndicator(Modifier.size(32.dp))
                        else Switch(checked = rotationOn, onCheckedChange = { setRotation(it) }, enabled = rotationFlippable)
                    },
                    enabled = rotationFlippable,
                    onClick = { setRotation(!rotationOn) },
                )
            }
        }
    }

    if (askKey && target is AccountsTarget.Cloud) {
        ApiKeyDialog(target.agent, onDismiss = { askKey = false }) { key ->
            askKey = false
            run("api-key") { cloud.saveKey(key, target.agent) }
        }
    }
    if (askKey && target is AccountsTarget.Device) {
        DeviceApiKeyDialog(keyOptions, remember(target.harness) { agentKeyTakesBaseUrl(target.harness) }, target.name, onDismiss = { askKey = false }) { k ->
            askKey = false
            val c = client ?: return@DeviceApiKeyDialog
            run("api-key") { keep(c.deviceAddApiKey(target.deviceId, target.harness, k.provider, k.key, k.name, k.baseUrl)) }
        }
    }
    renaming?.let { a ->
        TextPromptDialog("Rename account", a.title, "Rename", ZIcons.Rename, { renaming = null }) { name ->
            renaming = null
            val t = target as? AccountsTarget.Device ?: return@TextPromptDialog
            val c = client ?: return@TextPromptDialog
            run(a.id) { keep(c.deviceRenameAccount(t.deviceId, t.harness, a.id, name)) }
        }
    }
    codeRequest?.let { request ->
        PasteCodeDialog(onDismiss = { request.complete(null) }, onCode = { request.complete(it) })
    }
    removing?.let { a ->
        AlertDialog(
            onDismissRequest = { removing = null },
            icon = { ZIcon(ZIcons.Delete, null) },
            title = { Text("Remove account?") },
            text = {
                Text(
                    if (target is AccountsTarget.Cloud) "“${a.title}” will be removed from Cloud."
                    else "“${a.title}” will be signed out on $deviceName.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    removing = null
                    remove(a)
                }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { removing = null }) { Text("Cancel") } },
        )
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun AccountRow(
    a: Account,
    harness: String,
    index: Int,
    count: Int,
    busy: Boolean,
    activeLabel: String = "In use",
    onSwitch: () -> Unit,
    onRemove: (() -> Unit)?,
    onRename: (() -> Unit)? = null,
) {
    val view = LocalView.current
    var menu by remember { mutableStateOf(false) }
    val fixed = !a.active && !a.switchable
    Box {
        SegmentedListItem(
            onClick = { if (!a.active && a.switchable && !busy) onSwitch() },
            onLongClick = if (onRemove != null || onRename != null) ({
                view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                menu = true
            }) else null,
            shapes = segmentedShapes(index, count),
            colors = ListItemDefaults.segmentedColors(containerColor = cardColor()),
            leadingContent = {
                if (a.isKey) IconTile(ZIcons.Key, chipContainer(), MaterialTheme.colorScheme.onSurface) else AgentTile(harness)
            },
            supportingContent = if (a.detail != null || a.marks != null || a.usage.isNotEmpty() || a.note != null) {
                {
                    Column {
                        a.detail?.let { Text(it, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                        a.marks?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary) }
                        if (a.usage.isNotEmpty()) {
                            Spacer(Modifier.height(10.dp))
                            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                a.usage.take(3).forEach { UsageBar(it) }
                            }
                        }
                        a.note?.let {
                            Spacer(Modifier.height(6.dp))
                            Text(it, style = MaterialTheme.typography.bodySmall, color = Color(0xFFD97706))
                        }
                    }
                }
            } else {
                null
            },
            trailingContent = {
                when {
                    busy -> LoadingIndicator(Modifier.size(32.dp))
                    a.active -> InUseBadge(activeLabel)
                    a.switchable -> FilledTonalButton(onClick = onSwitch) { Text("Switch") }
                }
            },
        ) {
            Text(
                a.title,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
                color = if (fixed) MaterialTheme.colorScheme.outline else MaterialTheme.colorScheme.onSurface,
            )
        }
        Box(Modifier.align(Alignment.TopEnd)) {
            ActionMenu(
                menu,
                { menu = false },
                listOfNotNull(
                    if (!a.active && a.switchable) MenuAction("Switch to this account", ZIcons.Refresh) { onSwitch() } else null,
                    onRename?.let { MenuAction("Rename…", ZIcons.Rename) { it() } },
                    onRemove?.let { MenuAction("Remove account", ZIcons.Delete, destructive = true) { it() } },
                ),
            )
        }
    }
}

@Composable
private fun InUseBadge(label: String = "In use") {
    val tone = successColor()
    Surface(shape = RoundedCornerShape(8.dp), color = tone.copy(alpha = 0.12f), contentColor = tone) {
        Text(label, style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp))
    }
}

@Composable
private fun ApiKeyDialog(agent: CloudStore.Agent, onDismiss: () -> Unit, onSave: (String) -> Unit) {
    var key by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { ZIcon(ZIcons.Key, null) },
        title = { Text(agent.keyName) },
        text = {
            Column {
                Text("Cloud sessions use this key instead of a subscription sign-in.", style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(12.dp))
                OutlinedTextField(
                    key, { key = it.trim() },
                    singleLine = true,
                    placeholder = { Text(if (agent.key == "anthropic-key") "sk-ant-…" else "sk-…") },
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false),
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                )
            }
        },
        confirmButton = { TextButton(onClick = { onSave(key) }, enabled = key.isNotEmpty()) { Text("Save key") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** What the add-key dialog hands back. */
private class NewKey(val provider: String, val key: String, val name: String?, val baseUrl: String?)

/** A Base URL the engine takes: https, or http to this machine; blank means the provider's own. */
internal fun baseUrlProblem(url: String): String? {
    val u = url.trim()
    if (u.isEmpty()) return null
    val lower = u.lowercase()
    val local = Regex("^http://(localhost|127\\.0\\.0\\.1|\\[::1])(:\\d+)?(/.*)?$")
    return when {
        lower.startsWith("https://") && lower.length > "https://".length -> null
        local.matches(lower) -> null
        lower.startsWith("http://") -> "Use https, or http only for localhost."
        else -> "Starts with https://"
    }
}

/** An API key for an agent on another computer: which provider, the key, an optional name and Base URL. */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun DeviceApiKeyDialog(
    options: List<uniffi.zeron_core.ApiKeyOptionInfo>,
    takesBaseUrl: Boolean,
    deviceName: String,
    onDismiss: () -> Unit,
    onSave: (NewKey) -> Unit,
) {
    var provider by remember { mutableStateOf(options.first().provider) }
    var key by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var baseUrl by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val urlProblem = if (takesBaseUrl) baseUrlProblem(baseUrl) else null
    val label = options.firstOrNull { it.provider == provider }?.label ?: provider
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { ZIcon(ZIcons.Key, null) },
        title = { Text(if (options.size == 1) "$label API key" else "API key") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text("New sessions on $deviceName can use this key instead of a sign-in. It is sent to $deviceName and not kept on this phone.", style = MaterialTheme.typography.bodyMedium)
                if (options.size > 1) {
                    Spacer(Modifier.height(12.dp))
                    androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        options.forEach { o ->
                            androidx.compose.material3.FilterChip(
                                selected = o.provider == provider,
                                onClick = { provider = o.provider },
                                label = { Text(o.label) },
                            )
                        }
                    }
                }
                Spacer(Modifier.height(12.dp))
                OutlinedTextField(
                    key, { key = it.trim() },
                    singleLine = true,
                    label = { Text("$label key") },
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false),
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                )
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    name, { name = it },
                    singleLine = true,
                    label = { Text("Name (optional)") },
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth(),
                )
                if (takesBaseUrl) {
                    Spacer(Modifier.height(8.dp))
                    OutlinedTextField(
                        baseUrl, { baseUrl = it.trim() },
                        singleLine = true,
                        label = { Text("Base URL (optional)") },
                        placeholder = { Text("https://…") },
                        isError = urlProblem != null,
                        supportingText = { Text(urlProblem ?: "For a proxy or gateway in front of the API.") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
                        shape = RoundedCornerShape(16.dp),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onSave(NewKey(provider, key, name.trim().ifEmpty { null }, if (takesBaseUrl) baseUrl.trim().ifEmpty { null } else null)) },
                enabled = key.isNotEmpty() && urlProblem == null,
            ) { Text("Save key") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
private fun PasteCodeDialog(onDismiss: () -> Unit, onCode: (String) -> Unit) {
    var code by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Paste the code") },
        text = {
            Column {
                Text("Copy the code the sign-in page shows, then paste it here.", style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(12.dp))
                OutlinedTextField(
                    code, { code = it },
                    singleLine = true,
                    placeholder = { Text("Authorization code") },
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { TextButton(onClick = { onCode(code.trim()) }, enabled = code.isNotBlank()) { Text("Continue") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** A rotating agent's marks for one account: next up and its chats running now ("Next · 2 chats running"). */
private fun rotationMarks(a: DeviceAccountInfo): String? {
    if (!a.rotationActive) return null
    val chats = a.liveChats.toInt()
    return listOfNotNull(
        // A skip shows as the row's note instead — unless every account is at its limit and
        // the computer still starts the next chat here.
        when {
            a.rotationNext && a.rotationSkipped != null -> "Next — all at limit"
            a.rotationSkipped != null -> null
            a.rotationNext -> "Next"
            !a.inRotation -> "Not in rotation"
            else -> null
        },
        when (chats) {
            0 -> null
            1 -> "1 chat running"
            else -> "$chats chats running"
        },
    ).joinToString(" · ").ifEmpty { null }
}

/** "Skipped — usage limit until 3:40 PM", "Skipped — signed out"; none while rotation isn't in effect or the account is still next. */
private fun rotationSkipNote(a: DeviceAccountInfo): String? {
    val reason = a.rotationSkipped ?: return null
    if (!a.rotationActive || a.rotationNext) return null
    val what = reason.replaceFirstChar { it.lowercase() }
    val until = a.rotationSkippedUntilMs?.let { formatUntil(it) }
    return if (until != null) "Skipped — $what until $until" else "Skipped — $what"
}

/** When a skipped account is back: its time today ("3:40 PM"), "tomorrow at 3:40 PM", or the date ("Nov 3"). */
private fun formatUntil(ms: Long): String {
    val zone = java.time.ZoneId.systemDefault()
    val at = java.time.Instant.ofEpochMilli(ms).atZone(zone)
    val time = at.format(java.time.format.DateTimeFormatter.ofLocalizedTime(java.time.format.FormatStyle.SHORT))
    return when (java.time.temporal.ChronoUnit.DAYS.between(java.time.LocalDate.now(zone), at.toLocalDate())) {
        in Long.MIN_VALUE..0L -> time
        1L -> "tomorrow at $time"
        else -> at.format(java.time.format.DateTimeFormatter.ofPattern("MMM d"))
    }
}
