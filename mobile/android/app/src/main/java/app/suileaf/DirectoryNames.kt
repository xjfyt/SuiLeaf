package app.suileaf

import android.graphics.Rect
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.LinearLayout

/** Change a name where it was tapped. The original view stays intact until an acknowledged write. */
internal class DirectoryNames(private val activity: MainActivity, private val creation: LinearLayout) {
    private var editor: View? = null
    var arranging = false

    /** The name field belongs to the current row. Finish it before replacing that row. */
    fun ready(): Boolean {
        if (arranging) return false
        val current = editor ?: return true
        current.requestFocus()
        activity.toast("请先保存或取消当前名称")
        return false
    }

    fun edit(
        previous: View?, hint: String, value: String, note: String = "",
        submit: (String, failed: (String) -> Unit, finish: () -> Unit) -> Unit
    ) = with(activity) {
        if (!ready()) return@with
        val host = previous?.parent as? LinearLayout ?: creation
        val at = previous?.let { host.indexOfChild(it) } ?: 0
        if (at < 0) return@with
        val panel = column()
        val input = field(hint, value)
        fun close() {
            if (editor !== input) return
            editor = null
            getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(input.windowToken, 0)
            if (panel.parent === host) {
                host.removeView(panel)
                if (previous != null) host.addView(previous, at)
            }
        }
        val cancel = iconButton("close", "取消", action = ::close)
        val save = iconButton("check", "保存名称", true) {}
        panel.add(row().apply {
            add(input, 1f)
            gap(6)
            add(cancel)
            gap(6)
            add(save)
        })
        if (note.isNotBlank()) panel.add(text(note, 13, Faded))
        if (previous != null) host.removeView(previous)
        host.addView(panel, at, LinearLayout.LayoutParams(-1, -2))
        panel.enterMotion(writing = true)
        editor = input
        fun busy(state: Boolean) {
            input.isEnabled = !state
            cancel.isEnabled = !state
            save.isEnabled = !state
        }
        save.setOnClickListener {
            if (editor !== input || !save.isEnabled) return@setOnClickListener
            val next = input.text.toString().trim()
            if (next.isBlank()) {
                input.error = "请填写名称"
                return@setOnClickListener
            }
            if (next == value) return@setOnClickListener close()
            busy(true)
            submit(next, { message ->
                if (editor === input) {
                    busy(false)
                    input.requestFocus()
                    input.error = message
                }
            }, ::close)
        }
        input.setOnEditorActionListener { _, action, _ ->
            if (action == EditorInfo.IME_ACTION_DONE && save.isEnabled) save.performClick() else false
        }
        input.requestFocus()
        input.selectAll()
        input.post {
            if (input.isAttachedToWindow && input.hasFocus()) {
                input.requestRectangleOnScreen(Rect(0, 0, input.width, input.height))
                getSystemService(InputMethodManager::class.java)?.showSoftInput(input, InputMethodManager.SHOW_IMPLICIT)
            }
        }
    }
}
