package app.suileaf

import android.app.AlertDialog
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View

/** 让系统负责文字命中、选择手柄和剪贴板，正文的格式命令追加到原生菜单。 */
internal fun MainActivity.installWritingMenus(
    body: JournalInput,
    revision: () -> Long,
    canEdit: () -> Boolean,
    applyFormat: (EditorTarget, EditorFormat) -> Unit,
) {
    fun target() = EditorTarget(body.selectionStart, body.selectionEnd, revision())
    fun usable(mark: EditorTarget) = authForeground && body.isShown && body.isEnabled &&
        canEdit() && mark.validFor(body.length(), revision())

    fun choose(mark: EditorTarget) {
        if (!usable(mark)) return
        val choices = EditorFormat.entries - EditorFormat.TABLE
        showDialog(AlertDialog.Builder(this).setTitle("文字格式")
            .setItems(choices.map { it.title }.toTypedArray()) { _, index ->
                if (usable(mark)) applyFormat(mark, choices[index])
            }
            .setNegativeButton("取消", null))
    }

    // 选区拖动后以实际点击时的位置为准。只消费自有命令，不接管系统编辑动作。
    val formatId = View.generateViewId()
    val tableId = View.generateViewId()
    val callback = object : ActionMode.Callback {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
            onPrepareActionMode(mode, menu)
            return true
        }

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
            if (menu.findItem(formatId) != null) return false
            menu.add(Menu.NONE, formatId, Menu.CATEGORY_SECONDARY, "格式")
                .setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
            menu.add(Menu.NONE, tableId, Menu.CATEGORY_SECONDARY + 1, EditorFormat.TABLE.title)
            return true
        }

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            if (item.itemId != formatId && item.itemId != tableId) return false
            val mark = target()
            if (usable(mark)) {
                mode.finish()
                if (item.itemId == tableId) applyFormat(mark, EditorFormat.TABLE) else choose(mark)
            }
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) = Unit
    }
    body.customSelectionActionModeCallback = callback
    body.customInsertionActionModeCallback = callback

    // Android 的 EditText 已在创建右键菜单时将光标移动到指针位置或保留命中的选区。
    body.setOnCreateContextMenuListener { menu, _, _ ->
        if (body.selectingByTouch || !body.isEnabled) return@setOnCreateContextMenuListener
        val mark = target()
        if (!mark.validFor(body.length(), revision())) return@setOnCreateContextMenuListener
        (mark.shortcuts() + EditorFormat.TABLE).forEachIndexed { index, command ->
            menu.add(Menu.NONE, View.generateViewId(), Menu.CATEGORY_SECONDARY + index, command.title)
                .setOnMenuItemClickListener {
                    if (usable(mark)) applyFormat(mark, command)
                    true
                }
        }
        menu.add(Menu.NONE, formatId, Menu.CATEGORY_SECONDARY + 4, "更多格式…")
            .setOnMenuItemClickListener { choose(mark); true }
    }
}
