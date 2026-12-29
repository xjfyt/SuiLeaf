package app.suileaf

import android.app.AlertDialog
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.ScrollView
import org.json.JSONObject

/** Long press, mouse secondary click and a stylus button all use the same menu. */
internal fun View.directoryMenu(show: () -> Unit) {
    setOnLongClickListener { show(); true }
    setOnContextClickListener { show(); true }
}

internal class DirectoryAction(val symbol: String, val label: String, val run: () -> Unit)

/** Keep the menu in a secure, session-bound window. No editing behind it. */
internal fun MainActivity.showDirectoryMenu(
    target: View, title: String, actions: List<DirectoryAction>
) {
    if (!target.isAttachedToWindow || !target.hasWindowFocus() || !authForeground) return
    val active = activeCheck()
    val vault = vaultId
    val panel = column(8).apply { background = glass(26) }
    panel.add(text(title, 14, Faded, true).apply {
        isAccessibilityHeading = true
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        setPadding(dp(14), dp(12), dp(14), dp(10))
    })
    lateinit var dialog: AlertDialog
    for (action in actions) {
        val color = if (action.symbol == "trash") Danger else Ink
        panel.add(button(action.label) {
            if (!active() || !authForeground || !dialog.isShowing || !panel.hasWindowFocus() ||
                !target.isAttachedToWindow || vault.isBlank() || vaultId != vault
            ) return@button
            dialog.dismiss()
            action.run()
        }.apply {
            setTextColor(color)
            textSize = 16f
            gravity = Gravity.START or Gravity.CENTER_VERTICAL
            background = listFeedback(16)
            setCompoundDrawablesRelative(lineIcon(action.symbol, 20, color), null, null, null)
            compoundDrawablePadding = dp(14)
            elevation = 0f
            minHeight = dp(48)
        })
    }
    dialog = showDialog(AlertDialog.Builder(this).setView(ScrollView(this).apply { addView(panel) }))
    dialog.window?.apply {
        setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        setDimAmount(.23f)
        setLayout(minOf(dp(360), (resources.displayMetrics.widthPixels * .9f).toInt()), -2)
    }
    dialog.setCanceledOnTouchOutside(true)
    panel.viewTreeObserver.addOnWindowFocusChangeListener { if (!it) dialog.dismiss() }
    panel.enterMotion(writing = false)
}

/** Only a confirmed action can move a readable note to the recycle bin. */
internal fun MainActivity.trashFromDirectory(item: JSONObject, done: () -> Unit) {
    val id = item.str("id")
    val revision = item.str("rev")
    if (!availableNote(item, id, revision)) return toast("此笔记当前不可用")
    val active = activeCheck()
    val vault = vaultId
    showDialog(AlertDialog.Builder(this).setTitle("移入回收站？")
        .setMessage("可在回收站恢复这篇笔记，子文档会保留。")
        .setNegativeButton("取消", null).setPositiveButton("移入") { _, _ ->
            if (!active() || !authForeground || vault.isEmpty() || vault != vaultId) return@setPositiveButton
            worker({
                val status = invokeCore(json("op" to "status"))
                if (!active() || status.str("vaultId") != vault || !status.optBoolean("unlocked"))
                    throw CoreFailure("笔记库已切换，请刷新目录。")
                val note = invokeCore(json("op" to "get", "id" to id))
                if (!active() || !availableNote(note, id, revision))
                    throw CoreFailure("笔记已变更，请刷新目录。")
                invokeCore(json("op" to "delete", "id" to id, "rev" to revision))
            }) {
                savedLocally()
                forgetDirectoryNote(id)
                done()
            }
        })
}
