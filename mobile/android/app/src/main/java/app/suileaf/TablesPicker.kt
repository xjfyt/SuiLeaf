package app.suileaf

import android.app.AlertDialog
import org.json.JSONObject

internal const val LEDGER = "ledger"
private val tableIdPattern = Regex("[a-zA-Z0-9_-]{1,128}")

/** 只传递可写入笔记引用的内部 ID。内建收支表在首次保存视图前没有修订号。 */
internal data class TableChoice(
    val id: String, val rev: String, val kind: String,
    val locked: Boolean, val deleted: Boolean, val conflict: Boolean
) {
    val readable: Boolean
        get() = kind == "table" && !locked && !deleted && !conflict &&
            tableIdPattern.matches(id) && (id == LEDGER || rev.isNotBlank())

    fun deliverIfCurrent(current: TableChoice?, deliver: (String) -> Unit): Boolean {
        if (!readable || current == null || !current.readable || current != this) return false
        deliver(id)
        return true
    }
}

private fun JSONObject.tableChoice() = TableChoice(
    str("id"), str("rev"), str("kind"),
    optBoolean("locked"), optBoolean("deleted"), optBoolean("conflict")
)

internal fun JSONObject.tableTitle(): String =
    str("title").ifBlank { if (str("id") == LEDGER) "收支流水" else "未命名表格" }

internal fun JSONObject.availableTables(): List<JSONObject> =
    optJSONArray("items").objects().filter { it.tableChoice().readable }

/** 选择器打开期间可能发生同步。使用新的快照检查身份、权限与修订，再交给原页面。 */
internal fun MainActivity.deliverTable(record: JSONObject, deliver: (String) -> Unit) {
    val selected = record.tableChoice()
    if (!selected.readable) return toast("这张表暂时无法使用。")
    request(json("op" to "tables")) { response ->
        val current = response.optJSONArray("items").objects()
            .singleOrNull { it.str("id") == selected.id }?.tableChoice()
        if (!selected.deliverIfCurrent(current, deliver)) {
            toast("表格已变更或不可用，请重新选择。")
        }
    }
}

internal fun MainActivity.pickTableForInsertion(insert: (String) -> Unit) =
    pickTable("插入表格", true, insert)

internal fun MainActivity.pickTable(title: String, allowCreate: Boolean, select: (String) -> Unit) {
    val active = activeCheck()
    request(json("op" to "tables")) { response ->
        val options = response.availableTables()
        val counts = options.groupingBy { it.tableTitle() }.eachCount()
        val labels = options.map {
            val name = it.tableTitle()
            if (counts[name] == 1) name else "$name · ${it.str("id").takeLast(8)}"
        }
        val builder = AlertDialog.Builder(this).setTitle(title).setNegativeButton("取消", null)
        if (options.isEmpty()) builder.setMessage("暂无可用表格。")
        else builder.setItems(labels.toTypedArray()) { _, index ->
            if (active()) deliverTable(options[index], select)
        }
        if (allowCreate) builder.setNeutralButton("新建表格") { _, _ ->
            if (active()) newTable(select)
        }
        showDialog(builder)
    }
}
