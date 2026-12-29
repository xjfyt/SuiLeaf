package app.suileaf

/** Only these keys cross the Rust bridge. Invalid values fall back to system blue. */
internal class Appearance(mode: String, accent: String, systemDark: Boolean) {
    val mode = when (mode) {
        "light", "abyss" -> mode
        else -> "system"
    }
    val accent = when (accent) {
        "teal", "violet", "rose" -> accent
        else -> "blue"
    }
    val dark = this.mode == "abyss" || this.mode == "system" && systemDark
    val action = when (this.accent) {
        "teal" -> if (dark) 0xff40dccb else 0xff007d78
        "violet" -> if (dark) 0xffb599ff else 0xff6c4cd8
        "rose" -> if (dark) 0xffff95b8 else 0xffbc3467
        else -> if (dark) 0xff409fff else 0xff1677e6
    }.toInt()
    val ink = (if (dark) 0xffced5df else 0xff172d48).toInt()
    val canvas = (if (dark) 0xff000c18 else 0xffffffff).toInt()
    val panel = (if (dark) 0xff051336 else 0xffffffff).toInt()
    val edge = (if (dark) 0xff1d3a61 else 0xffdbe8f7).toInt()
    val muted = (if (dark) 0xffa3b6d4 else 0xff526a84).toInt()
    val danger = (if (dark) 0xffff8e9b else 0xffb33035).toInt()
    val accentText = (if (dark) 0xff000c18 else 0xffffffff).toInt()
    val mist = mix(panel, action, if (dark) 19 else 9)
}

/** A single-task host uses the same immutable palette on all visible views. */
@Volatile internal var palette = Appearance("system", "blue", false)
internal val Ink get() = palette.ink
internal val Pine get() = palette.action
internal val Paper get() = palette.canvas
internal val Faded get() = palette.muted
internal val Mist get() = palette.mist
internal val Danger get() = palette.danger
internal val White get() = palette.panel
internal val OnAccent get() = palette.accentText
internal val Border get() = palette.edge
internal val darkMode get() = palette.dark

internal fun tint(color: Int, alpha: Int) = (alpha shl 24) or (color and 0x00ffffff)

internal fun mix(from: Int, to: Int, percent: Int): Int {
    fun channel(shift: Int): Int {
        val a = (from ushr shift) and 255
        val b = (to ushr shift) and 255
        return (a * (100 - percent) + b * percent + 50) / 100 shl shift
    }
    return 0xff000000.toInt() or channel(16) or channel(8) or channel(0)
}
