package app.suileaf

import android.app.AlertDialog
import android.view.Gravity
import android.view.ViewGroup
import android.widget.NumberPicker
import android.widget.SeekBar

/** Every dialog and data-table callback must still refer to this document and selection revision. */
internal fun MainActivity.tableTools(
    body: JournalInput,
    target: EditorTarget,
    revision: () -> Long,
    canEdit: () -> Boolean,
    privateNote: Boolean,
    applyPatch: (MarkdownEdit) -> Unit,
) {
    val active = activeCheck()
    fun valid() = active() && authForeground && body.isShown && body.isEnabled &&
        canEdit() && target.validFor(body.length(), revision())
    if (!valid()) return

    fun choose(title: String, actions: List<Pair<String, () -> Unit>>) {
        showDialog(AlertDialog.Builder(this).setTitle(title)
            .setItems(actions.map { it.first }.toTypedArray()) { _, which ->
                if (valid()) actions[which].second()
            }.setNegativeButton("取消", null))
    }

    fun confirm(title: String, change: () -> MarkdownEdit) {
        showDialog(AlertDialog.Builder(this).setTitle(title)
            .setNegativeButton("取消", null)
            .setPositiveButton("删除") { _, _ -> if (valid()) applyPatch(change()) })
    }

    val unlink = removeTableEmbed(body.committed, target)
    if (unlink != null) {
        showDialog(AlertDialog.Builder(this).setTitle("移除这处数据表引用？")
            .setMessage("原表和其他笔记里的引用都会保留。")
            .setNegativeButton("取消", null)
            .setPositiveButton("移除引用") { _, _ -> if (valid()) applyPatch(unlink) })
        return
    }

    val table = MarkdownTable.at(body.committed, target)
    if (table != null) {
        val position = if (table.row == 0) "表头" else "第 " + table.row + " 行"
        val column = "第 " + (table.column + 1) + " 列"
        choose("$position · $column", buildList {
            add("调整列宽…" to {
                editColumnWidth(table) { units -> if (valid()) applyPatch(table.width(units)) }
            })
            add("在下方插入行" to { applyPatch(table.changeRow(true)) })
            if (table.grid.rules.size < 64) add("在右侧插入列" to { applyPatch(table.changeColumn(true)) })
            if (table.row > 0) add("删除当前行" to {
                confirm("删除$position 及其中的内容？") { table.changeRow(false) }
            })
            if (table.grid.rules.size > 1) add("删除当前列" to {
                confirm("删除$column 及其中的内容？") { table.changeColumn(false) }
            })
            add("删除整个表格" to { confirm("删除表格及其全部内容？", table::remove) })
        })
        return
    }

    fun createGrid() = chooseGridSize { rows, columns ->
        if (valid()) applyPatch(insertMarkdownGrid(body.text, target, rows, columns))
    }

    fun link(id: String) {
        if (privateNote || !valid()) return
        val token = tableEmbed(id) ?: return toast("表格标识无效")
        val start = minOf(target.anchor, target.caret)
        applyPatch(markdownEdit(body.text, start, start, token, block = true))
    }

    if (privateNote) createGrid()
    else choose("插入表格", listOf(
        "普通表格 · 自选行列" to { createGrid() },
        "新建数据表 · 筛选与计算" to { newTable(::link) },
        "引用已有数据表" to { pickTable("引用数据表", ::link) }
    ))
}

private fun MainActivity.chooseGridSize(insert: (Int, Int) -> Unit) {
    fun picker(label: String, max: Int) = NumberPicker(this).apply {
        minValue = 1
        maxValue = max
        value = 2
        wrapSelectorWheel = false
        contentDescription = label
        descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
    }
    val rows = picker("数据行", 20)
    val columns = picker("列", 12)
    val panel = column(16).apply {
        add(row().apply {
            for (picker in listOf(rows, columns)) {
                add(column().apply {
                    add(text(picker.contentDescription.toString(), 14, Faded).apply { gravity = Gravity.CENTER })
                    add(picker)
                }, 1f)
            }
        })
        add(text("表头会自动添加。", 13, Faded).apply { gravity = Gravity.CENTER })
    }
    showDialog(AlertDialog.Builder(this).setTitle("普通表格").setView(panel)
        .setNegativeButton("取消", null)
        .setPositiveButton("插入") { _, _ -> insert(rows.value, columns.value) })
}

private fun MainActivity.editColumnWidth(table: MarkdownTable, update: (Int?) -> Unit) {
    val units = table.grid.widths?.get(table.column) ?: 16
    val label = text((units * 8).toString() + " dp", 16, Ink, true)
    val slider = SeekBar(this).apply {
        contentDescription = "列宽"
        min = 6
        max = 100
        progress = units
        setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(bar: SeekBar, value: Int, fromUser: Boolean) {
                label.text = (value * 8).toString() + " dp"
            }
            override fun onStartTrackingTouch(bar: SeekBar) = Unit
            override fun onStopTrackingTouch(bar: SeekBar) = Unit
        })
    }
    val panel = column(20).apply {
        add(label)
        gap()
        add(slider)
    }
    showDialog(AlertDialog.Builder(this).setTitle("第 " + (table.column + 1) + " 列宽度").setView(panel)
        .setNegativeButton("取消", null)
        .setNeutralButton("全表自动") { _, _ -> update(null) }
        .setPositiveButton("应用") { _, _ -> update(slider.progress) })
}
