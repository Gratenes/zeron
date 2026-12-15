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

    fun load(prefs: SharedPreferences) {
        store = prefs
        links = prefs.getBoolean("ui.linksInBrowser", false)
        enter = prefs.getBoolean("ui.enterSends", false)
        hide = prefs.getBoolean("ui.hideEmails", false)
    }

    private fun save(key: String, on: Boolean) {
        store?.edit()?.putBoolean(key, on)?.apply()
    }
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
