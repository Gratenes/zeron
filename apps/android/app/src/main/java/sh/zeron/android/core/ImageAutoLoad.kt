package sh.zeron.android.core

const val METERED_AUTO_LOAD_BYTES: Long = 2L * 1024 * 1024

fun autoLoadCap(metered: Boolean, tapped: Boolean): ULong? =
    if (tapped || !metered) null else METERED_AUTO_LOAD_BYTES.toULong()

fun tapToLoadLabel(bytes: Long?): String {
    if (bytes == null || bytes <= 0) return "Tap to load"
    val mb = bytes / (1024.0 * 1024.0)
    return "Tap to load · " + if (mb >= 10) "${mb.toInt()} MB" else "%.1f MB".format(java.util.Locale.ROOT, mb)
}
