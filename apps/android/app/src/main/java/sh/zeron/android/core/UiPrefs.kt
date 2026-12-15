package sh.zeron.android.core

import android.content.SharedPreferences
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * Small per-phone preferences read from places with no model at hand (link handling, text
 * formatting). Compose state, so whatever shows them redraws when they change.
 */
object UiPrefs {
    private var store: SharedPreferences? = null

    private var links by mutableStateOf(false)
    private var enter by mutableStateOf(false)
    private var hide by mutableStateOf(false)
    private var textScale by mutableStateOf(1f)
    private var math by mutableStateOf(true)
    private var face by mutableStateOf(MATH_FACES.first())
    private var mathPct by mutableStateOf(100)

    /** Links in a chat open in the browser app instead of a tab inside Zeron. */
    var linksInBrowser: Boolean
        get() = links
        set(on) { links = on; save("ui.linksInBrowser", on) }

    /** Enter on a hardware keyboard sends; Shift+Enter starts a new line. */
    var enterSends: Boolean
        get() = enter
        set(on) { enter = on; save("ui.enterSends", on) }

    /** Email addresses show as j•••@example.com (screen sharing, screenshots). */
    var hideEmails: Boolean
        get() = hide
        set(on) { hide = on; save("ui.hideEmails", on) }

    /** Chat text size, on top of the system font size (1 = as the system sets it). */
    var chatTextScale: Float
        get() = textScale
        set(v) { textScale = v; store?.edit()?.putFloat("ui.chatTextScale", v)?.apply() }

    /** Typeset math in chats ($x^2$); off shows the TeX source. */
    var mathRender: Boolean
        get() = math
        set(on) { math = on; save("ui.mathRender", on) }

    /** The math font's key ([MATH_FACES]). */
    var mathFace: String
        get() = face
        set(v) { face = v; store?.edit()?.putString("ui.mathFace", v)?.apply() }

    /** Math size as a percent of the text beside it. */
    var mathSize: Int
        get() = mathPct
        set(v) { mathPct = v; store?.edit()?.putInt("ui.mathSize", v)?.apply() }

    fun load(prefs: SharedPreferences) {
        store = prefs
        links = prefs.getBoolean("ui.linksInBrowser", false)
        enter = prefs.getBoolean("ui.enterSends", false)
        hide = prefs.getBoolean("ui.hideEmails", false)
        textScale = prefs.getFloat("ui.chatTextScale", 1f).takeIf { it in CHAT_TEXT_SCALES } ?: 1f
        math = prefs.getBoolean("ui.mathRender", true)
        face = prefs.getString("ui.mathFace", null)?.takeIf { it in MATH_FACES } ?: MATH_FACES.first()
        mathPct = prefs.getInt("ui.mathSize", 100).takeIf { it in MATH_SIZES } ?: 100
    }

    private fun save(key: String, on: Boolean) {
        store?.edit()?.putBoolean(key, on)?.apply()
    }
}

/** Chat text sizes, as a factor of the system's font size. */
val CHAT_TEXT_SCALES = listOf(0.85f, 1f, 1.15f, 1.3f, 1.5f)

fun chatTextScaleLabel(scale: Float): String = when (scale) {
    0.85f -> "Small"
    1f -> "Default"
    1.15f -> "Large"
    1.3f -> "Larger"
    1.5f -> "Largest"
    else -> "${(scale * 100).toInt()}%"
}

/** Math fonts, the core's [uniffi.zeron_core.MathFace] by key (iOS's keys). */
val MATH_FACES = listOf("fira", "stixTwo", "computerModern", "libertinus", "pagella", "euler")
val MATH_SIZES = listOf(90, 100, 110, 120, 135, 150)

fun mathFaceLabel(key: String): String = when (key) {
    "fira" -> "Fira Math"
    "stixTwo" -> "STIX Two"
    "computerModern" -> "Computer Modern"
    "libertinus" -> "Libertinus"
    "pagella" -> "Palatino"
    "euler" -> "Euler"
    else -> key
}

fun mathFaceDetail(key: String): String = when (key) {
    "fira" -> "A sans that sits beside the interface font"
    "stixTwo" -> "A serif with the Times-like TeX look"
    "computerModern" -> "The classic LaTeX look"
    "libertinus" -> "A warm book serif"
    "pagella" -> "TeX Gyre Pagella, a Palatino serif"
    "euler" -> "Zapf's upright, hand-drawn math"
    else -> ""
}

/** j•••@example.com: the first letter and the domain, so you can still tell accounts apart. */
internal fun maskEmail(email: String): String {
    val at = email.indexOf('@')
    if (at <= 0) return email
    return email.take(1) + "•••" + email.substring(at)
}

/** [text] with email addresses masked when [UiPrefs.hideEmails] is on. */
fun privateText(text: String): String =
    if (!UiPrefs.hideEmails) text else EMAIL.replace(text) { maskEmail(it.value) }

@JvmName("privateTextOrNull")
fun privateText(text: String?): String? = text?.let { privateText(it) }

private val EMAIL = Regex("[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\\.[A-Za-z]{2,}")
