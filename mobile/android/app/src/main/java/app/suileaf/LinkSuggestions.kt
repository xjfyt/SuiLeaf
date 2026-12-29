package app.suileaf

import android.text.TextUtils
import android.view.View
import android.widget.HorizontalScrollView

/** A short-lived row of local results above the IME. No dialog steals text composition. */
internal class LinkSuggestions(
    private val host: MainActivity,
    private val body: JournalInput,
    private val origin: () -> LinkOrigin?,
    private val confirm: (() -> Unit) -> Unit,
    private val insert: (MarkdownEdit) -> Unit,
) {
    private val active = host.activeCheck()
    private val row = host.row()
    val view = HorizontalScrollView(host).apply {
        isHorizontalScrollBarEnabled = false
        visibility = View.GONE
        setPadding(host.dp(3), host.dp(3), host.dp(3), host.dp(3))
        addView(row)
    }
    private val refresh = Runnable { load() }
    @Volatile private var token = Any()
    private var choosing = false

    fun hide() {
        token = Any()
        view.removeCallbacks(refresh)
        if (view.visibility == View.VISIBLE) {
            view.visibility = View.GONE
            row.removeAllViews()
        }
    }

    fun schedule() {
        hide()
        if (active() && !choosing && body.isShown && body.hasFocus() && !body.composing)
            view.postDelayed(refresh, 150)
    }

    private fun current() = if (!active() || !host.authForeground || !body.isShown || !body.hasFocus() ||
        !body.isEnabled || body.composing) null else origin()

    private fun load() {
        val expected = current() ?: return
        val source = body.committed
        val request = token
        host.worker({
            if (token !== request || !expected.prompt.inProse(source) || token !== request) emptyList()
            else expected.targets(host.invokeCore(expected.query()))
        }, {}) { entries ->
            if (token !== request || entries.isEmpty() || expected != current()) return@worker
            row.removeAllViews()
            for (entry in entries) {
                val context = listOf(entry.date, entry.path)
                    .filter { it.isNotBlank() && it != entry.label }.joinToString(" · ")
                val label = if (context.isEmpty() || entry.create) entry.label else "${entry.label}  ·  $context"
                row.add(host.button(label, entry.create) { choose(request, expected, entry) }.apply {
                    maxWidth = host.dp(242)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    val icon = when {
                        entry.create -> "plus"
                        entry.date.isNotEmpty() -> "calendar"
                        else -> "link"
                    }
                    setCompoundDrawablesRelative(host.lineIcon(icon, 17, if (entry.create) OnAccent else Pine),
                        null, null, null)
                    compoundDrawablePadding = host.dp(6)
                })
                row.gap(6)
            }
            view.scrollTo(0, 0)
            view.visibility = View.VISIBLE
        }
    }

    private fun choose(request: Any, expected: LinkOrigin, entry: LinkTarget) {
        if (choosing || request !== token || expected != current()) return
        hide()
        // Save the source first. This can give an untitled draft its initial identity.
        confirm {
            val source = current() ?: return@confirm
            if (choosing || source.prompt != expected.prompt || expected.vault != source.vault ||
                source.today != expected.today || (expected.id.isNotEmpty() && source.id != expected.id)) return@confirm
            hide()
            choosing = true
            val selection = token
            host.worker({
                source.resolve(entry, { selection === token && active() }, host::invokeCore)
            }, {
                choosing = false
                if (selection === token) host.toast(it)
                schedule()
            }) { markdown ->
                choosing = false
                if (entry.create) host.savedLocally()
                if (selection === token && source == current()) insert(source.prompt.replacement(markdown))
                else {
                    host.toast("编辑位置已变化，请重新选择链接。")
                    schedule()
                }
            }
        }
    }
}
