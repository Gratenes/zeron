package sh.zeron.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import sh.zeron.android.design.ZIcon
import sh.zeron.android.design.ZIcons
import uniffi.zeron_core.UsageWindowInfo

/** How long each plan window lasts, by the label core gives it. */
internal fun windowSpanMs(label: String): Long? = when (label.lowercase()) {
    "session" -> 5 * 3_600_000L
    "day" -> 24 * 3_600_000L
    "week" -> 7 * 86_400_000L
    "month" -> 30 * 86_400_000L
    else -> null
}

/**
 * A plan window that will run out before it resets, at the pace it has been used so far.
 * [leftMs] is how long until it fills; 0 when it already has.
 */
internal data class Runway(val window: String, val leftMs: Long, val resetsAtMs: Long)

/**
 * The window that fills first, if any fills before its reset. The pace is the share used over
 * the time since the window opened; too early in a window (under 10%) or too little use says nothing.
 */
internal fun runway(windows: List<UsageWindowInfo>, nowMs: Long): Runway? = windows.mapNotNull { w ->
    val resets = w.resetsAtMs ?: return@mapNotNull null
    if (resets <= nowMs) return@mapNotNull null
    val used = w.usedFraction.toDouble()
    if (used >= 1.0) return@mapNotNull Runway(w.label, 0, resets)
    val span = windowSpanMs(w.label) ?: return@mapNotNull null
    val elapsed = span - (resets - nowMs)
    if (elapsed < span / 10 || used < 0.05) return@mapNotNull null
    val left = ((1.0 - used) * elapsed / used).toLong()
    // Only when it fills clearly before the reset: "on pace" is not a warning.
    if (nowMs + left >= resets - span / 20) null else Runway(w.label, left, resets)
}.minByOrNull { it.leftMs }

/** "About 40 minutes", "About 3 hours", "About 2 days". */
internal fun runwayLabel(leftMs: Long): String {
    val minutes = leftMs / 60_000
    return when {
        minutes < 2 -> "A minute or so"
        minutes < 60 -> "About ${(minutes + 4) / 5 * 5} minutes"
        minutes < 48 * 60 -> ((minutes + 30) / 60).let { "About $it hour${if (it == 1L) "" else "s"}" }
        else -> (minutes / 1440).let { "About $it days" }
    }
}

/** "at 11:21 PM" today or tonight, "on Wed" later. */
internal fun resetPhrase(ms: Long, now: Long = System.currentTimeMillis()): String =
    if (ms - now < 20 * 3_600_000L) "at ${resetLabel(ms, now)}" else "on ${resetLabel(ms, now)}"

/** Warns when the account in use will hit its limit before the window resets. */
@Composable
internal fun RunwayCard(r: Runway, account: String?, sessions: Int, modifier: Modifier = Modifier) {
    val full = r.leftMs <= 0
    Surface(shape = RoundedCornerShape(28.dp), color = cardColor(), modifier = modifier.fillMaxWidth()) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                ZIcon(ZIcons.Warning, null, Modifier.size(22.dp), tint = if (full) MaterialTheme.colorScheme.error else warningColor())
                Spacer(Modifier.width(12.dp))
                Text(
                    if (full) "${r.window} limit reached" else "${runwayLabel(r.leftMs)} of runway",
                    style = MaterialTheme.typography.titleMedium,
                )
            }
            val who = listOfNotNull(
                if (sessions > 1 && account != null) "$sessions sessions share $account." else null,
                if (full) "New turns wait until it resets ${resetPhrase(r.resetsAtMs)}."
                else "At this pace the ${r.window.lowercase()} window fills before it resets ${resetPhrase(r.resetsAtMs)}.",
            ).joinToString(" ")
            Text(who, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
