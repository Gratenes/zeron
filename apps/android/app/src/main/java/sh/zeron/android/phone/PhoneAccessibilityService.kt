package sh.zeron.android.phone

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Path
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.util.Base64
import android.view.Display
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import java.io.ByteArrayOutputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.json.JSONArray
import org.json.JSONObject

/**
 * The phone's eyes and hands for agents. Android binds it once the person turns it on in
 * Settings → Accessibility, restarts it after the app is killed or the phone reboots, and it
 * stays bound while on. Every method here runs on a tool thread and waits for the system.
 */
class PhoneAccessibilityService : AccessibilityService() {
    /** The nodes of the last [readScreen], by the ids it gave. */
    private val nodes = ConcurrentHashMap<String, AccessibilityNodeInfo>()

    override fun onServiceConnected() {
        super.onServiceConnected()
        instance = this
        // Android keeps this service bound, and its process with it: the phone link rides on it,
        // with no foreground service and no permanent notification.
        PhoneLink.onAccessibilityBound(applicationContext)
    }

    override fun onUnbind(intent: Intent?): Boolean {
        if (instance === this) instance = null
        PhoneLink.onAccessibilityGone(applicationContext)
        return super.onUnbind(intent)
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        // Any click, long click, scroll or touch that isn't ours is the person using the phone (agents don't unlock
        // over them). Only the kind of event is looked at, never its content.
        when (event?.eventType) {
            AccessibilityEvent.TYPE_VIEW_CLICKED, AccessibilityEvent.TYPE_VIEW_LONG_CLICKED,
            AccessibilityEvent.TYPE_VIEW_SCROLLED, AccessibilityEvent.TYPE_TOUCH_INTERACTION_START -> PhoneUnlock.onTouch()
        }
    }

    override fun onInterrupt() = Unit

    // ── reading ──────────────────────────────────────────────────────────────

    fun foregroundPackage(): String? = rootInActiveWindow?.packageName?.toString()

    /** The foreground window as a flat list of nodes, in reading order. */
    fun readScreen(maxNodes: Int): JSONObject {
        val root = rootInActiveWindow ?: throw PhoneToolException("no active window (the screen may be off or locked)")
        val pkg = root.packageName?.toString().orEmpty()
        if (pkg in BLOCKED_PACKAGES) throw PhoneToolException("$pkg is never shown to agents")
        val out = JSONArray()
        nodes.clear()
        var truncated = false
        val queue = ArrayDeque<Pair<AccessibilityNodeInfo, String?>>()
        queue.add(root to null)
        var next = 0
        while (queue.isNotEmpty()) {
            val (node, parent) = queue.removeFirst()
            if (!node.isVisibleToUser) continue
            if (out.length() >= maxNodes) {
                truncated = true
                break
            }
            val id = "n${next++}"
            nodes[id] = node
            out.put(describe(node, id, parent))
            for (i in 0 until node.childCount) node.getChild(i)?.let { queue.add(it to id) }
        }
        val result = JSONObject().put("package", pkg).put("nodes", out).put("truncated", truncated)
            .put("note", "bounds are screen pixels: left, top, right, bottom")
        // The on-screen keyboard is its own window: a tap on it types, or starts voice typing. Its bounds, if it is up.
        val ime = imeBounds()
        result.put("keyboard", ime?.let { JSONObject().put("bounds", JSONArray(it.toList())) } ?: JSONObject.NULL)
        // What is typed in the focused field (the draft, before Send), best effort: Compose fields expose it too.
        result.put("focusedField", focusedField(root) ?: JSONObject.NULL)
        return result
    }

    /** The focused (or else the first) editable node's text, so an agent can check a draft before it presses Send. */
    private fun focusedField(root: AccessibilityNodeInfo): JSONObject? {
        var field = runCatching { root.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }.getOrNull()?.takeIf { it.isEditable }
        if (field == null) field = nodes.values.firstOrNull { it.isEditable && it.isFocused } ?: nodes.values.firstOrNull { it.isEditable }
        field ?: return null
        val showingHint = field.isShowingHintText
        val o = JSONObject().put("editable", true).put("showingHint", showingHint)
        o.put("text", if (field.isPassword) "[password field]" else if (showingHint) "" else (field.text?.toString().orEmpty()).take(2000))
        if (Build.VERSION.SDK_INT >= 26) field.hintText?.toString()?.takeIf { it.isNotEmpty() }?.let { o.put("hint", it.take(200)) }
        nodes.entries.firstOrNull { it.value == field }?.let { o.put("node", it.key) }
        o.put("focused", field.isFocused)
        return o
    }

    /** The on-screen keyboard's window bounds (left, top, right, bottom), or null when there is none. */
    fun imeBounds(): IntArray? = runCatching {
        windows.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }?.let { w ->
            Rect().also(w::getBoundsInScreen).takeIf { !it.isEmpty }?.let { intArrayOf(it.left, it.top, it.right, it.bottom) }
        }
    }.getOrNull()

    private fun describe(node: AccessibilityNodeInfo, id: String, parent: String?): JSONObject {
        val bounds = Rect().also(node::getBoundsInScreen)
        val o = JSONObject().put("id", id).put("class", node.className?.toString()?.substringAfterLast('.'))
        if (parent != null) o.put("parent", parent)
        if (node.isPassword) {
            o.put("text", "[password field]")
        } else {
            node.text?.toString()?.takeIf { it.isNotEmpty() }?.let { o.put("text", it.take(500)) }
        }
        node.contentDescription?.toString()?.takeIf { it.isNotEmpty() }?.let { o.put("desc", it.take(300)) }
        node.viewIdResourceName?.let { o.put("resId", it) }
        o.put("bounds", JSONArray(listOf(bounds.left, bounds.top, bounds.right, bounds.bottom)))
        val flags = JSONArray()
        if (node.isClickable) flags.put("clickable")
        if (node.isEditable) flags.put("editable")
        if (node.isScrollable) flags.put("scrollable")
        if (node.isChecked) flags.put("checked")
        if (node.isFocused) flags.put("focused")
        if (!node.isEnabled) flags.put("disabled")
        if (flags.length() > 0) o.put("flags", flags)
        return o
    }

    /** A node from the last read, refreshed: it must still be on screen. */
    private fun node(id: String): AccessibilityNodeInfo {
        val node = nodes[id] ?: throw PhoneToolException("unknown node $id: read the screen again (phone_screen_read)")
        if (!node.refresh()) throw PhoneToolException("node $id is gone: the screen changed, read it again")
        if (node.packageName?.toString() in BLOCKED_PACKAGES) throw PhoneToolException("that app is never driven by agents")
        return node
    }

    /** Controls refuse to act on the apps that are never driven. */
    private fun guardForeground() {
        val pkg = foregroundPackage()
        if (pkg != null && pkg in BLOCKED_PACKAGES) throw PhoneToolException("$pkg is never driven by agents")
    }

    // ── acting ───────────────────────────────────────────────────────────────

    fun tap(args: JSONObject): JSONObject {
        PhoneUnlock.ours(2500)
        guardForeground()
        val id = args.optString("node").takeIf { it.isNotEmpty() }
        if (id != null) {
            val target = node(id)
            guardKeyboardNode(target, args)
            guardSend(target)
            var click: AccessibilityNodeInfo? = target
            while (click != null && !click.isClickable) click = click.parent
            if (click != null && click.performAction(AccessibilityNodeInfo.ACTION_CLICK)) {
                return JSONObject().put("ok", true).put("how", "click")
            }
            val b = Rect().also(target::getBoundsInScreen)
            return tapAt(b.exactCenterX(), b.exactCenterY(), 60)
        }
        val (x, y, note) = point(args)
        guardKeyboardPoint(x, y, args)
        guardSendAt(x, y)
        return tapAt(x, y, 60).also { r -> note?.let { r.put("warning", it) } }
    }

    fun longPress(args: JSONObject): JSONObject {
        PhoneUnlock.ours(2500)
        guardForeground()
        val ms = args.optLong("duration_ms", 800).coerceIn(300, 3000)
        val id = args.optString("node").takeIf { it.isNotEmpty() }
        if (id != null) {
            val target = node(id)
            guardKeyboardNode(target, args)
            if (target.performAction(AccessibilityNodeInfo.ACTION_LONG_CLICK)) return JSONObject().put("ok", true).put("how", "long click")
            val b = Rect().also(target::getBoundsInScreen)
            return tapAt(b.exactCenterX(), b.exactCenterY(), ms)
        }
        val (x, y, note) = point(args)
        guardKeyboardPoint(x, y, args)
        return tapAt(x, y, ms).also { r -> note?.let { r.put("warning", it) } }
    }

    /**
     * A tap's screen point, and a warning if it may not be what the agent meant. `space` is "screen" (default: pixels,
     * the same as a node's bounds in phone_screen_read) or "screenshot" (a point read off the last phone_screenshot,
     * which is downscaled: it is scaled up here).
     */
    private fun point(args: JSONObject): Triple<Float, Float, String?> {
        if (!args.has("x") || !args.has("y")) throw PhoneToolException("name a node, or give x and y")
        val x = args.getDouble("x").toFloat()
        val y = args.getDouble("y").toFloat()
        return pointIn(args.optString("space", "screen"), x, y)
    }

    private fun pointIn(space: String, x: Float, y: Float): Triple<Float, Float, String?> {
        val shot = lastShot
        return when (space) {
            "screenshot" -> {
                val s = shot?.takeIf { System.currentTimeMillis() - it.at <= ScreenSpace.FRESH_MS }
                    ?: throw PhoneToolException("space \"screenshot\" needs a phone_screenshot from the last 10 minutes to scale from: take one first")
                val (sx, sy) = ScreenSpace.toScreen(x, y, s)
                Triple(sx, sy, null)
            }
            "screen", "" -> {
                val warn = if (ScreenSpace.looksLikeScreenshotSpace(x, y, shot, System.currentTimeMillis()))
                    "These are screen pixels. Your last screenshot was scaled down ${"%.2f".format(shot!!.scale)}x (it is ${shot.width}x${shot.height}, the screen ${shot.screenWidth}x${shot.screenHeight}): if you read this point off the screenshot, pass space:\"screenshot\" so it is scaled up."
                else null
                Triple(x, y, warn)
            }
            else -> throw PhoneToolException("space is \"screen\" (pixels, like node bounds) or \"screenshot\" (a point read off the last phone_screenshot)")
        }
    }

    // ── guards: the keyboard, and "Send" in messaging apps ──────────────────────

    /** A tap by coordinates onto the keyboard types a key or starts voice typing: refused unless asked for. */
    private fun guardKeyboardPoint(x: Float, y: Float, args: JSONObject) {
        if (args.optBoolean("allow_keyboard", false)) return
        val ime = imeBounds()
        if (ScreenSpace.inside(x, y, ime)) {
            throw PhoneToolException("NOT TAPPED: (${x.toInt()}, ${y.toInt()}) is on the on-screen keyboard (bounds ${ime!!.joinToString(",")}): a tap there types a key or starts voice typing. Tap a node by id, use phone_type to put text in a field, or pass allow_keyboard:true if you mean to press a key. (If you read these coordinates off a screenshot, pass space:\"screenshot\".)")
        }
    }

    private fun guardKeyboardNode(node: AccessibilityNodeInfo, args: JSONObject) {
        if (args.optBoolean("allow_keyboard", false)) return
        val inIme = runCatching { node.window?.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }.getOrDefault(false)
        if (inIme) throw PhoneToolException("NOT TAPPED: that node is part of the on-screen keyboard: a tap there types a key or starts voice typing. Use phone_type to put text in a field, or pass allow_keyboard:true if you mean to press a key.")
    }

    /** With "Ask me before agents press Send in a messaging app" on: show the draft and ask, before a send button is pressed. */
    private fun guardSend(node: AccessibilityNodeInfo) {
        if (!PhoneSettings(this).confirmMessagingSends) return
        val pkg = node.packageName?.toString()
        if (!MessagingGuard.isMessagingApp(pkg)) return
        var n: AccessibilityNodeInfo? = node
        var label: String? = null
        while (n != null && label == null) { label = (n.contentDescription ?: n.text)?.toString(); n = n.parent }
        if (!MessagingGuard.isSendLabel(label) && !MessagingGuard.isSendLabel((node.contentDescription ?: node.text)?.toString())) return
        val draft = rootInActiveWindow?.let { focusedField(it)?.optString("text") }.orEmpty()
        if (!PhoneConfirm.ask(this, "An agent wants to press Send in ${pkg?.substringAfterLast('.')}", draft.ifBlank { "(the draft isn't readable)" })) {
            throw PhoneToolException("NOT SENT: the person declined to let Send be pressed (or didn't answer in ${PhoneConfirm.WAIT_SECONDS} s)")
        }
    }

    private fun guardSendAt(x: Float, y: Float) {
        if (!PhoneSettings(this).confirmMessagingSends) return
        val root = rootInActiveWindow ?: return
        if (!MessagingGuard.isMessagingApp(root.packageName?.toString())) return
        // The deepest node under the point with a send label.
        val queue = ArrayDeque<AccessibilityNodeInfo>()
        queue.add(root)
        var hit: AccessibilityNodeInfo? = null
        while (queue.isNotEmpty()) {
            val n = queue.removeFirst()
            val b = Rect().also(n::getBoundsInScreen)
            if (b.contains(x.toInt(), y.toInt()) && MessagingGuard.isSendLabel((n.contentDescription ?: n.text)?.toString())) hit = n
            for (i in 0 until n.childCount) n.getChild(i)?.let(queue::add)
        }
        hit?.let { guardSend(it) }
    }

    private fun tapAt(x: Float, y: Float, ms: Long): JSONObject {
        val path = Path().apply { moveTo(x, y) }
        if (!gesture(path, ms)) throw PhoneToolException("the tap was not performed (the screen may be locked, or the app blocks gestures)")
        return JSONObject().put("ok", true).put("how", "gesture").put("x", x.toInt()).put("y", y.toInt())
    }

    fun type(args: JSONObject): JSONObject {
        PhoneUnlock.ours(2500)
        guardForeground()
        val text = args.optString("text", "")
        val id = args.optString("node").takeIf { it.isNotEmpty() }
        val field = if (id != null) node(id) else rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
            ?: throw PhoneToolException("no text field has focus: tap one first, or name its node")
        if (field.isPassword) throw PhoneToolException("password fields are never typed into by agents")
        if (!field.isEditable) throw PhoneToolException("that node is not a text field")
        field.performAction(AccessibilityNodeInfo.ACTION_FOCUS)
        val existing = if (args.optBoolean("append", false) && !field.isShowingHintText) field.text?.toString().orEmpty() else ""
        val set = Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, existing + text)
        }
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, set)) throw PhoneToolException("the field refused the text")
        var submitted = false
        if (args.optBoolean("submit", false)) {
            submitted = field.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)
        }
        return JSONObject().put("ok", true).put("chars", text.length).put("submitted", submitted)
    }

    fun swipe(args: JSONObject): JSONObject {
        PhoneUnlock.ours(2500)
        guardForeground()
        val m = resources.displayMetrics
        val w = m.widthPixels.toFloat()
        val h = m.heightPixels.toFloat()
        val ms = args.optLong("duration_ms", 300).coerceIn(50, 3000)
        val path = Path()
        val direction = args.optString("direction").takeIf { it.isNotEmpty() }
        if (direction != null) {
            val d = args.optDouble("distance", 0.5).coerceIn(0.1, 0.9).toFloat()
            val cx = w / 2
            val cy = h / 2
            // The content moves the way the finger does: `up` drags from low to high.
            when (direction) {
                "up" -> { path.moveTo(cx, cy + h * d / 2); path.lineTo(cx, cy - h * d / 2) }
                "down" -> { path.moveTo(cx, cy - h * d / 2); path.lineTo(cx, cy + h * d / 2) }
                "left" -> { path.moveTo(cx + w * d / 2, cy); path.lineTo(cx - w * d / 2, cy) }
                "right" -> { path.moveTo(cx - w * d / 2, cy); path.lineTo(cx + w * d / 2, cy) }
                else -> throw PhoneToolException("direction is up, down, left or right")
            }
        } else {
            if (!args.has("from_x") || !args.has("to_x")) throw PhoneToolException("give a direction, or from_x, from_y, to_x and to_y")
            val space = args.optString("space", "screen")
            val (fx, fy, _) = pointIn(space, args.getDouble("from_x").toFloat(), args.getDouble("from_y").toFloat())
            val (tx, ty, _) = pointIn(space, args.getDouble("to_x").toFloat(), args.getDouble("to_y").toFloat())
            guardKeyboardPoint(fx, fy, args)
            path.moveTo(fx, fy)
            path.lineTo(tx, ty)
        }
        if (!gesture(path, ms)) throw PhoneToolException("the swipe was not performed")
        return JSONObject().put("ok", true)
    }

    fun scroll(args: JSONObject): JSONObject {
        PhoneUnlock.ours(2500)
        guardForeground()
        val forward = when (args.optString("direction")) {
            "forward" -> true
            "backward" -> false
            else -> throw PhoneToolException("direction is forward or backward")
        }
        val id = args.optString("node").takeIf { it.isNotEmpty() }
        val target = if (id != null) node(id) else nodes.values.firstOrNull { it.isScrollable && it.refresh() }
            ?: throw PhoneToolException("no scrollable node: read the screen, or name one")
        val ok = target.performAction(if (forward) AccessibilityNodeInfo.ACTION_SCROLL_FORWARD else AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD)
        if (!ok) throw PhoneToolException("that node can't scroll further that way")
        return JSONObject().put("ok", true)
    }

    fun press(args: JSONObject): JSONObject {
        val action = when (args.optString("button")) {
            "back" -> GLOBAL_ACTION_BACK
            "home" -> GLOBAL_ACTION_HOME
            "recents" -> GLOBAL_ACTION_RECENTS
            "notifications" -> GLOBAL_ACTION_NOTIFICATIONS
            "quick_settings" -> GLOBAL_ACTION_QUICK_SETTINGS
            "lock_screen" -> GLOBAL_ACTION_LOCK_SCREEN
            else -> throw PhoneToolException("button is back, home, recents, notifications, quick_settings or lock_screen")
        }
        if (!performGlobalAction(action)) throw PhoneToolException("the phone refused that button")
        return JSONObject().put("ok", true)
    }

    fun screenshot(maxEdge: Int): JSONObject {
        if (Build.VERSION.SDK_INT < 30) throw PhoneToolException("screenshots need Android 11 or newer")
        val pkg = foregroundPackage()
        if (pkg != null && pkg in BLOCKED_PACKAGES) throw PhoneToolException("$pkg is never shown to agents")
        val latch = CountDownLatch(1)
        var bitmap: Bitmap? = null
        var failure: String? = null
        takeScreenshot(Display.DEFAULT_DISPLAY, mainExecutor, object : TakeScreenshotCallback {
            override fun onSuccess(result: ScreenshotResult) {
                val buffer = result.hardwareBuffer
                bitmap = Bitmap.wrapHardwareBuffer(buffer, result.colorSpace)?.copy(Bitmap.Config.ARGB_8888, false)
                buffer.close()
                latch.countDown()
            }

            override fun onFailure(errorCode: Int) {
                failure = when (errorCode) {
                    ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT -> "screenshots can't be taken that often: wait a second"
                    ERROR_TAKE_SCREENSHOT_SECURE_WINDOW -> "this screen is marked secure by its app and can't be captured"
                    ERROR_TAKE_SCREENSHOT_INVALID_DISPLAY -> "no display to capture"
                    else -> "the phone could not take a screenshot (code $errorCode)"
                }
                latch.countDown()
            }
        })
        if (!latch.await(5, TimeUnit.SECONDS)) throw PhoneToolException("the screenshot timed out")
        failure?.let { throw PhoneToolException(it) }
        val full = bitmap ?: throw PhoneToolException("the screenshot was empty")
        val scale = minOf(1f, maxEdge.toFloat() / maxOf(full.width, full.height))
        val shot = if (scale < 1f) Bitmap.createScaledBitmap(full, (full.width * scale).toInt(), (full.height * scale).toInt(), true) else full
        val bytes = ByteArrayOutputStream().also { shot.compress(Bitmap.CompressFormat.JPEG, 70, it) }.toByteArray()
        lastShot = ScreenSpace.Shot(shot.width, shot.height, full.width, full.height, System.currentTimeMillis())
        val factor = full.width.toFloat() / shot.width
        return JSONObject().put("jpegBase64", Base64.encodeToString(bytes, Base64.NO_WRAP))
            .put("width", shot.width).put("height", shot.height)
            .put("screenWidth", full.width).put("screenHeight", full.height)
            .put("scale", factor.toDouble())
            .put("package", pkg ?: JSONObject.NULL)
            .put("note", "This picture is ${shot.width}x${shot.height}; the screen is ${full.width}x${full.height} (${"%.3f".format(factor)}x). To tap a point you read off it, pass x, y with space:\"screenshot\" (scaled for you); coordinates without it are screen pixels, like node bounds in phone_screen_read.")
    }

    private fun gesture(path: Path, durationMs: Long): Boolean {
        PhoneUnlock.ours(durationMs + 1500)
        val gesture = GestureDescription.Builder().addStroke(GestureDescription.StrokeDescription(path, 0, durationMs.coerceAtLeast(1))).build()
        val done = CountDownLatch(1)
        var ok = false
        val accepted = dispatchGesture(gesture, object : GestureResultCallback() {
            override fun onCompleted(g: GestureDescription?) {
                ok = true
                done.countDown()
            }

            override fun onCancelled(g: GestureDescription?) = done.countDown()
        }, null)
        if (!accepted) return false
        done.await(durationMs + 3000, TimeUnit.MILLISECONDS)
        return ok
    }

    // ── Google Messages ──────────────────────────────────────────────────────

    /**
     * Opens a Google Messages conversation with [number] with [text] in the compose box and taps Send: the way to
     * answer in a chat (RCS) when there is no reply notification. Messages picks the transport (RCS when both
     * sides have it). Returns the transport the screen announced (`rcs`, `sms`, `unknown`); with [requireRcs] it
     * sends only if that is rcs, and throws before sending otherwise.
     */
    fun sendInMessages(number: String, text: String, requireRcs: Boolean): String {
        val messages = "com.google.android.apps.messaging"
        PhoneUnlock.ours(25_000)
        // One number, or several (a group) separated by commas.
        val target = number.split(',').joinToString(",") { android.net.Uri.encode(it.trim()) }
        val intent = Intent(Intent.ACTION_SENDTO, android.net.Uri.parse("smsto:$target"))
            .setPackage(messages).putExtra("sms_body", text).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        try {
            startActivity(intent)
        } catch (e: Exception) {
            throw PhoneToolException("Google Messages can't be opened here (${e.javaClass.simpleName}): is it installed?")
        }
        var screen: MessagesScreen? = null
        for (i in 0 until 45) {
            Thread.sleep(400)
            // The window can be something else for a moment (the shade, a switch of apps): ask Messages again, twice.
            if ((i == 14 || i == 28) && screen?.field == null) runCatching { startActivity(intent) }
            val root = messagesRoot() ?: continue
            screen = scanMessages(root)
            if (screen.send != null && screen.field != null) break
        }
        val field = screen?.field
        var send = screen?.send
        if (field == null) throw PhoneToolException("Google Messages didn't open a compose box for $number (is it the default messaging app, and is it set up?)")
        // The text goes in through the intent; if it didn't arrive, put it in.
        val shown = if (field.isShowingHintText) "" else field.text?.toString().orEmpty()
        if (shown.trim() != text.trim()) {
            val set = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
            field.performAction(AccessibilityNodeInfo.ACTION_FOCUS)
            if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, set)) throw PhoneToolException("Google Messages' compose box refused the text")
            Thread.sleep(600)
            rootInActiveWindow?.let { r -> scanMessages(r).also { m -> m.send?.let { send = it }; if (m.header != null) screen = m } }
        }
        val s = send ?: throw PhoneToolException("couldn't find Google Messages' Send button")
        val hint = if (Build.VERSION.SDK_INT >= 26) field.hintText?.toString() else null
        val label = s.contentDescription?.toString() ?: s.text?.toString() ?: s.getChild(0)?.contentDescription?.toString()
        val transport = MessagesUi.transportOf(label, hint, screen?.header)
        if (requireRcs && transport != "rcs") {
            performGlobalAction(GLOBAL_ACTION_BACK)
            throw PhoneToolException(
                if (transport == "sms") "Google Messages says this conversation is SMS (the person isn't on RCS), so nothing was sent."
                else "Google Messages' compose screen doesn't say whether this goes by RCS, so nothing was sent.",
            )
        }
        if (!s.isEnabled || !s.performAction(AccessibilityNodeInfo.ACTION_CLICK)) throw PhoneToolException("Google Messages' Send button didn't respond")
        Thread.sleep(800)
        return transport
    }

    /** What a Google Messages conversation screen shows: its compose box, its Send button, the line that says how it will go. */
    private fun labelsOf(root: AccessibilityNodeInfo): List<String> {
        val out = ArrayList<String>()
        val queue = ArrayDeque<AccessibilityNodeInfo>()
        queue.add(root)
        while (queue.isNotEmpty()) {
            val n = queue.removeFirst()
            if (n.isVisibleToUser) {
                n.text?.toString()?.takeIf { it.isNotBlank() }?.let(out::add)
                n.contentDescription?.toString()?.takeIf { it.isNotBlank() }?.let(out::add)
            }
            for (i in 0 until n.childCount) n.getChild(i)?.let(queue::add)
        }
        return out
    }

    private fun clickableAncestor(n: AccessibilityNodeInfo): AccessibilityNodeInfo? {
        var t: AccessibilityNodeInfo? = n
        while (t != null && !t.isClickable) t = t.parent
        return t
    }

    private fun findByLabel(root: AccessibilityNodeInfo, accept: (String) -> Boolean): AccessibilityNodeInfo? {
        val queue = ArrayDeque<AccessibilityNodeInfo>()
        queue.add(root)
        while (queue.isNotEmpty()) {
            val n = queue.removeFirst()
            if (n.isVisibleToUser) {
                val a = n.text?.toString()
                val b = n.contentDescription?.toString()
                if ((a != null && accept(a)) || (b != null && accept(b))) return n
            }
            for (i in 0 until n.childCount) n.getChild(i)?.let(queue::add)
        }
        return null
    }

    /** Google Messages' window: the active one, else any other window of it (the shade or a heads-up can be the active one). */
    private fun messagesRoot(): AccessibilityNodeInfo? {
        val messages = "com.google.android.apps.messaging"
        rootInActiveWindow?.takeIf { it.packageName?.toString() == messages }?.let { return it }
        return runCatching { windows.firstNotNullOfOrNull { w -> w.root?.takeIf { it.packageName?.toString() == messages } } }.getOrNull()
    }

    /**
     * Opens Google Messages with files to send to [number]: first straight into the conversation, else through
     * Messages' own share sheet (pick the conversation). Taps Send only when the compose screen shows the files
     * attached. Returns the transport its Send button announces. Unproven on a real phone until tried.
     */
    fun sendAttachmentsInMessages(number: String, text: String, uris: List<android.net.Uri>, mimes: List<String>, names: List<String>, who: String?, requireRcs: Boolean): String {
        val messages = "com.google.android.apps.messaging"
        PhoneUnlock.ours(60_000)
        for (u in uris) grantUriPermission(messages, u, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        fun withStreams(i: Intent): Intent {
            val clip = android.content.ClipData.newRawUri("files", uris[0]).also { c -> uris.drop(1).forEach { c.addItem(android.content.ClipData.Item(it)) } }
            i.clipData = clip
            i.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            return i
        }
        fun launch(i: Intent) = try { startActivity(i) } catch (e: Exception) { throw PhoneToolException("Google Messages can't be opened here (${e.javaClass.simpleName}): is it installed?") }
        fun composeScreen(seconds: Int, pick: Boolean): MessagesScreen? {
            val digits = number.filter { it.isDigit() }.takeLast(7)
            for (i in 0 until seconds * 2) {
                Thread.sleep(500)
                val root = messagesRoot() ?: continue
                val screen = scanMessages(root)
                if (screen.send != null && screen.field != null) return screen
                if (pick) {
                    // Messages' share sheet lists conversations: choose the one with this person.
                    val hit = findByLabel(root) { l -> (digits.length >= 7 && l.filter { it.isDigit() }.endsWith(digits)) || (!who.isNullOrBlank() && l.equals(who, ignoreCase = true)) }
                    hit?.let { clickableAncestor(it)?.performAction(AccessibilityNodeInfo.ACTION_CLICK) }
                }
            }
            return null
        }
        fun attached(): Boolean = messagesRoot()?.let { MessagesUi.showsAttachment(labelsOf(it), names) } == true
        var screen: MessagesScreen? = null
        var ok = false
        // Route 1 (one file): the conversation opens with the file already attached.
        if (uris.size == 1) {
            launch(withStreams(Intent(Intent.ACTION_SENDTO, android.net.Uri.parse("smsto:" + android.net.Uri.encode(number))).setPackage(messages)
                .putExtra("sms_body", text).putExtra(Intent.EXTRA_STREAM, uris[0])))
            screen = composeScreen(10, false)
            for (i in 0 until 6) { if (screen != null && attached()) { ok = true; break }; Thread.sleep(500) }
            if (!ok) { performGlobalAction(GLOBAL_ACTION_BACK); Thread.sleep(500) }
        }
        // Route 2: Messages' share sheet, then pick the conversation.
        if (!ok) {
            val send = Intent(if (uris.size == 1) Intent.ACTION_SEND else Intent.ACTION_SEND_MULTIPLE).setPackage(messages)
            send.type = if (mimes.distinct().size == 1) mimes[0] else "*/*"
            if (uris.size == 1) send.putExtra(Intent.EXTRA_STREAM, uris[0]) else send.putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(uris))
            if (text.isNotBlank()) send.putExtra(Intent.EXTRA_TEXT, text)
            launch(withStreams(send))
            screen = composeScreen(20, true)
            for (i in 0 until 6) { if (screen != null && attached()) { ok = true; break }; Thread.sleep(500) }
        }
        if (!ok || screen == null) {
            performGlobalAction(GLOBAL_ACTION_BACK)
            throw PhoneToolException("Google Messages' compose screen didn't show the file(s) attached, so nothing was sent. (This route is untested on this phone: the conversation or attachment label wasn't recognised.)")
        }
        val fresh = messagesRoot()?.let(::scanMessages) ?: screen
        val s = fresh.send ?: screen.send ?: throw PhoneToolException("couldn't find Google Messages' Send button")
        val field = fresh.field ?: screen.field
        val hint = if (Build.VERSION.SDK_INT >= 26) field?.hintText?.toString() else null
        val label = s.contentDescription?.toString() ?: s.text?.toString() ?: s.getChild(0)?.contentDescription?.toString()
        val transport = MessagesUi.transportOf(label, hint, fresh.header ?: screen.header)
        if (requireRcs && transport != "rcs") {
            performGlobalAction(GLOBAL_ACTION_BACK)
            throw PhoneToolException(if (transport == "sms") "Google Messages says this conversation is SMS/MMS (the person isn't on RCS), so nothing was sent." else "Google Messages' compose screen doesn't say whether this goes by RCS, so nothing was sent.")
        }
        if (!s.isEnabled || !s.performAction(AccessibilityNodeInfo.ACTION_CLICK)) throw PhoneToolException("Google Messages' Send button didn't respond")
        Thread.sleep(800)
        return transport
    }

    /**
     * Opens the conversation with [number], finds the bubble whose text starts like [bubbleText] (scrolling back a
     * few screens), long-presses it and taps [emoji] in the reaction picker. Unproven on a real phone.
     */
    fun reactInMessages(number: String, bubbleText: String, emoji: String) {
        val messages = "com.google.android.apps.messaging"
        PhoneUnlock.ours(40_000)
        val intent = Intent(Intent.ACTION_SENDTO, android.net.Uri.parse("smsto:" + android.net.Uri.encode(number)))
            .setPackage(messages).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        try { startActivity(intent) } catch (e: Exception) { throw PhoneToolException("Google Messages can't be opened here (${e.javaClass.simpleName}): is it installed?") }
        val needle = bubbleText.replace(Regex("\\s+"), " ").take(40)
        var bubble: AccessibilityNodeInfo? = null
        for (round in 0 until 8) {
            for (i in 0 until 6) {
                Thread.sleep(400)
                val root = messagesRoot() ?: continue
                bubble = findByLabel(root) { l -> l.replace(Regex("\\s+"), " ").contains(needle) }
                if (bubble != null) break
            }
            if (bubble != null) break
            val m = resources.displayMetrics
            gesture(Path().apply { moveTo(m.widthPixels / 2f, m.heightPixels * 0.35f); lineTo(m.widthPixels / 2f, m.heightPixels * 0.75f) }, 300)
        }
        val target = bubble ?: throw PhoneToolException("couldn't find that message on screen in Google Messages (looked back a few screens)")
        var t: AccessibilityNodeInfo? = target
        while (t != null && !t.isLongClickable) t = t.parent
        val pressed = t?.performAction(AccessibilityNodeInfo.ACTION_LONG_CLICK) == true || run {
            val b = Rect().also(target::getBoundsInScreen)
            longPressAt(b.exactCenterX(), b.exactCenterY())
        }
        if (!pressed) throw PhoneToolException("couldn't long-press the message")
        val bare = emoji.replace("\uFE0F", "")
        var pick: AccessibilityNodeInfo? = null
        for (i in 0 until 10) {
            Thread.sleep(400)
            val root = messagesRoot() ?: continue
            pick = findByLabel(root) { l -> l.replace("\uFE0F", "").trim() == bare || l.replace("\uFE0F", "").contains(bare) && l.length <= bare.length + 14 }
            if (pick != null) break
        }
        val chosen = pick ?: run {
            performGlobalAction(GLOBAL_ACTION_BACK)
            throw PhoneToolException("Google Messages' reaction picker didn't show $emoji (the picker's labels weren't recognised; nothing was sent)")
        }
        val click = clickableAncestor(chosen) ?: chosen
        if (!click.performAction(AccessibilityNodeInfo.ACTION_CLICK)) {
            val b = Rect().also(chosen::getBoundsInScreen)
            tapAt(b.exactCenterX(), b.exactCenterY())
        }
        Thread.sleep(800)
    }

    private fun tapAt(x: Float, y: Float) { gesture(Path().apply { moveTo(x, y) }, 60) }

    private fun longPressAt(x: Float, y: Float): Boolean = gesture(Path().apply { moveTo(x, y) }, 700)

    private class MessagesScreen(val field: AccessibilityNodeInfo?, val send: AccessibilityNodeInfo?, val header: String?)

    private fun scanMessages(root: AccessibilityNodeInfo): MessagesScreen {
        var field: AccessibilityNodeInfo? = null
        var send: AccessibilityNodeInfo? = null
        var header: String? = null
        val queue = ArrayDeque<AccessibilityNodeInfo>()
        queue.add(root)
        while (queue.isNotEmpty()) {
            val n = queue.removeFirst()
            if (n.isVisibleToUser) {
                if (field == null && n.isEditable && n.className?.toString()?.contains("EditText") == true) field = n
                val label = n.contentDescription?.toString() ?: n.text?.toString()
                if (send == null && (MessagesUi.isSendButton(label) || n.viewIdResourceName?.endsWith("Draft:Send") == true)) {
                    // The label may be on a child of the button that takes the click.
                    var target: AccessibilityNodeInfo? = n
                    while (target != null && !target.isClickable) target = target.parent
                    send = target ?: n
                }
                if (header == null && MessagesUi.isComposeHeader(n.text?.toString())) header = n.text?.toString()
            }
            for (i in 0 until n.childCount) n.getChild(i)?.let(queue::add)
        }
        return MessagesScreen(field, send, header)
    }

    // ── the lock screen ──────────────────────────────────────────────────────

    /**
     * Swipes up on the lock screen to open its PIN pad. [attempt] varies the stroke: the first starts a little above
     * the bottom edge, off the in-display fingerprint sensor (a swipe that starts on it is taken by the sensor, which
     * Nothing OS puts at the bottom centre), the others start left of it, and faster.
     */
    fun swipeUpFromBottom(attempt: Int = 0) {
        val m = resources.displayMetrics
        val w = m.widthPixels.toFloat()
        val h = m.heightPixels.toFloat()
        val (x, y0, ms) = when (attempt) {
            0 -> Triple(w * 0.5f, h * 0.78f, 250L)
            1 -> Triple(w * 0.25f, h * 0.90f, 180L)
            else -> Triple(w * 0.5f, h * 0.70f, 120L)
        }
        gesture(Path().apply { moveTo(x, y0); lineTo(x, h * 0.22f) }, ms)
    }

    fun pressBack() { performGlobalAction(GLOBAL_ACTION_BACK) }

    fun pressHome() { performGlobalAction(GLOBAL_ACTION_HOME) }

    fun lockScreen(): Boolean = performGlobalAction(GLOBAL_ACTION_LOCK_SCREEN)

    /**
     * Presses the digits of [pin] on the lock screen's PIN pad (the keys are found by their ids `key0`…`key9`, or a
     * clickable digit), then Enter if there is one. False if there is no PIN pad to be found: nothing was pressed.
     * The digits are never logged.
     */
    fun enterPin(pin: String): Boolean {
        var keys: Map<Char, AccessibilityNodeInfo> = emptyMap()
        for (attempt in 0 until 6) {
            keys = pinKeys()
            if (keys.keys.containsAll(pin.toSet())) break
            Thread.sleep(500)
        }
        if (!keys.keys.containsAll(pin.toSet())) return false
        PhoneUnlock.ours(pin.length * 400L + 2500)
        for (digit in pin) {
            val key = keys[digit] ?: return false
            press(key)
            Thread.sleep(180)
        }
        Thread.sleep(300)
        // Most PIN pads unlock on Enter (some at once, when the length is known).
        pinEnter()?.let { press(it) }
        return true
    }

    private fun press(node: AccessibilityNodeInfo) {
        var n: AccessibilityNodeInfo? = node
        while (n != null && !n.isClickable) n = n.parent
        if (n != null && n.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return
        val b = Rect().also(node::getBoundsInScreen)
        val path = Path().apply { moveTo(b.exactCenterX(), b.exactCenterY()) }
        gesture(path, 60)
    }

    /** The roots to search for the PIN pad: the active window's, and every other window's (the bouncer can be one). */
    private fun lockRoots(): List<AccessibilityNodeInfo> {
        val roots = ArrayList<AccessibilityNodeInfo>()
        rootInActiveWindow?.let(roots::add)
        runCatching { windows.forEach { w -> w.root?.let(roots::add) } }
        return roots
    }

    private fun padNode(n: AccessibilityNodeInfo) = PadNode(n.viewIdResourceName, n.text?.toString(), n.contentDescription?.toString(), n.packageName?.toString(), n.isVisibleToUser)

    private fun pinKeys(): Map<Char, AccessibilityNodeInfo> {
        val found = HashMap<Char, AccessibilityNodeInfo>()
        for (root in lockRoots()) {
            val queue = ArrayDeque<AccessibilityNodeInfo>()
            queue.add(root)
            while (queue.isNotEmpty()) {
                val n = queue.removeFirst()
                val digit = PinPad.digit(padNode(n), root.packageName?.toString())
                if (digit != null && digit !in found) found[digit] = n
                for (i in 0 until n.childCount) n.getChild(i)?.let(queue::add)
            }
            if (found.size >= 10) break
        }
        return found
    }

    /** Whether a PIN pad (any digit keys) is on the screen now. */
    fun pinPadShown(): Boolean = pinKeys().size >= 4

    private fun pinEnter(): AccessibilityNodeInfo? {
        for (root in lockRoots()) {
            val queue = ArrayDeque<AccessibilityNodeInfo>()
            queue.add(root)
            while (queue.isNotEmpty()) {
                val n = queue.removeFirst()
                if (PinPad.isEnter(padNode(n))) return n
                for (i in 0 until n.childCount) n.getChild(i)?.let(queue::add)
            }
        }
        return null
    }

    companion object {
        @Volatile
        var instance: PhoneAccessibilityService? = null
            private set

        /** The last screenshot's size and the screen's, for scaling a point read off it. */
        @Volatile
        var lastShot: ScreenSpace.Shot? = null

        /** Apps that are never read or driven: this one, and the system's own prompts that grant power. */
        val BLOCKED_PACKAGES = setOf("sh.zeron.android", "com.android.packageinstaller", "com.google.android.packageinstaller")
    }
}
