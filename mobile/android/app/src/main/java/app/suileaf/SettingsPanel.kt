package app.suileaf

import android.content.res.ColorStateList
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import org.json.JSONObject

/** Never keep an editor bitmap behind the sheet. The host restores the saved document by identity. */
internal fun MainActivity.settingsPanel(): LinearLayout {
    val body = column().apply { setPadding(dp(12), dp(4), dp(12), dp(18)) }
    val sheet = column().apply {
        background = glass(29)
        clipToOutline = true
        softShadow(15f)
        // Consume taps on padding, dividers and the header inside the sheet.
        isClickable = true
        isFocusable = false
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        add(row().apply {
            setPaddingRelative(dp(14), dp(12), dp(14), dp(10))
            add(iconButton("close", "关闭设置") { back() })
            gap(12)
            add(text("设置", 21, Ink, true).apply { isAccessibilityHeading = true }, 1f)
        })
        add(ScrollView(this@settingsPanel).apply {
            clipToPadding = false
            addView(body)
        }, 1f)
    }
    val shade = object : FrameLayout(this) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val w = MeasureSpec.getSize(widthMeasureSpec)
            val h = MeasureSpec.getSize(heightMeasureSpec)
            val horizontal = maxOf(minOf(dp(16), w / 18), (w - dp(640)) / 2)
            val vertical = maxOf(minOf(dp(28), h / 14), (h - dp(790)) / 2)
            setPadding(horizontal, vertical, horizontal, vertical)
            super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        }
    }.apply {
        setBackgroundColor(mix(Mist, Ink, if (darkMode) 3 else 12))
        setOnClickListener { back() }
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        addView(sheet, FrameLayout.LayoutParams(-1, -1, Gravity.CENTER))
    }
    replaceContent(shade)
    return body
}

/** Only a matching, idle, explicitly configured password vault may change the device preference. */
internal data class AutoSyncChoice(
    val vaultId: String, val revision: String, val enabled: Boolean, val running: Boolean
) {
    companion object {
        fun read(status: JSONObject, id: String): AutoSyncChoice? {
            if (id.isBlank() || status.opt("vaultId") != id || status.opt("unlocked") != true ||
                status.opt("hasPassword") != true || status.opt("configured") != true) return null
            val revision = status.opt("syncRevision") as? String ?: return null
            if (revision.isBlank()) return null
            return AutoSyncChoice(id, revision, status.opt("autoSync") as? Boolean ?: return null,
                status.opt("syncing") as? Boolean ?: return null)
        }
    }

    fun change(live: JSONObject, next: Boolean): JSONObject {
        if (running || next == enabled || read(live, vaultId) != this)
            throw CoreFailure("同步连接或状态已变化，请检查后再试。")
        return json("op" to "setAutoSync", "vaultId" to vaultId, "syncRevision" to revision, "autoSync" to next)
    }

    fun confirms(result: JSONObject, next: Boolean): Boolean {
        val updated = read(result, vaultId) ?: return false
        return updated.revision != revision && updated.enabled == next && next != enabled
    }
}

internal fun MainActivity.syncSwitch(): Switch = Switch(this).apply {
    text = "自动同步"
    textSize = 16f
    setTextColor(Ink)
    minimumHeight = dp(52)
    setPaddingRelative(dp(13), dp(8), dp(12), dp(8))
    background = listFeedback(19)
    val states = arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf())
    thumbTintList = ColorStateList(states, intArrayOf(Pine, Faded))
    trackTintList = ColorStateList(states, intArrayOf(tint(Pine, 92), tint(Faded, 56)))
    isSaveEnabled = false
    isEnabled = false
}

/** The mutable connection lives in Rust. Never send endpoint fields or credentials from this row. */
internal class SyncSwitchBinding(
    private val host: MainActivity, val view: Switch,
    private val pending: (Boolean) -> Unit
) {
    private var choice: AutoSyncChoice? = null
    private var setting = false
    private var binding = false

    init {
        view.setOnCheckedChangeListener { _, enabled ->
            if (!binding && !setting) choice?.let { write(it, enabled) }
        }
    }

    fun refresh(latest: AutoSyncChoice?) {
        if (setting) return
        choice = latest
        binding = true
        view.isChecked = choice?.enabled == true
        binding = false
        view.isEnabled = choice?.running == false
        view.alpha = if (view.isEnabled) 1f else .58f
    }

    private fun write(previous: AutoSyncChoice, enabled: Boolean) = with(host) {
        val current = activeCheck()
        setting = true
        view.isEnabled = false
        pending(true)
        fun complete(status: JSONObject) {
            if (!refreshAccess(status)) return lock()
            setting = false
            pending(false)
            statusObserver?.invoke(status)
        }
        worker({
            val command = previous.change(invokeCore(json("op" to "status")), enabled)
            if (!current()) throw CoreFailure("操作已取消。")
            invokeCore(command)
        }, { message ->
            toast(message)
            // Re-read on error. The core might have persisted a change before returning a failure.
            request(json("op" to "status"), { lock() }, ::complete)
        }) { status ->
            complete(status)
            if (!previous.confirms(status, enabled)) toast("未能确认同步方式，请重新检查。")
            else if (enabled) checkSyncSoon()
        }
    }
}
