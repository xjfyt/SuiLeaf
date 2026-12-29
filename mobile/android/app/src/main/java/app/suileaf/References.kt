package app.suileaf

import android.app.AlertDialog
import android.text.TextUtils
import android.view.View
import android.widget.HorizontalScrollView
import org.json.JSONObject

/** Resolve only internal ids after an explicit tap. A document can never supply an intent. */
internal fun MainActivity.openReferences(note: JSONObject, body: String, includeTables: Boolean) {
    val links = localLinks(body, includeTables && !note.optBoolean("locked"))
    if (links.isEmpty()) {
        toast("未找到可打开的笔记或数据表引用。")
        return
    }
    val labels = links.map { link ->
        val kind = when (link.type) {
            "table" -> if (link.id == "ledger") "收支表" else "数据表"
            "block" -> "段落所属笔记"
            else -> "笔记"
        }
        "$kind · ${link.label.ifBlank { link.id.takeLast(8) }}"
    }
    showDialog(AlertDialog.Builder(this).setTitle("打开引用")
        .setItems(labels.toTypedArray()) { _, index ->
            val target = links[index]
            val id = if (target.type == "block") note.optJSONObject("blockTargets")?.str(target.id)
                else target.id
            if (id.isNullOrBlank()) toast("这条引用尚未关联到本机笔记。")
            else if (target.type == "table") goTables(id)
            else request(json("op" to "metadata", "id" to id)) { found ->
                when {
                    found.str("id") != id || found.str("kind") != "note" || found.optBoolean("deleted") ->
                        toast("这篇笔记在本机不可用。")
                    found.optBoolean("conflict") -> showConflicts()
                    else -> openNote(id, found.optBoolean("locked"))
                }
            }
        }.setNegativeButton("取消", null))
}

internal fun MainActivity.insertNoteReference(insert: (String) -> Unit) {
    request(json("op" to "search", "query" to "")) { result ->
        val options = result.optJSONArray("items").objects().filter {
            !it.optBoolean("locked") && !it.optBoolean("deleted") && !it.optBoolean("conflict")
        }
        if (options.isEmpty()) {
            toast("暂无可引用的内容。")
            return@request
        }
        val labels = options.map {
            it.str("title").ifBlank { it.str("date") }.ifBlank { "未命名" }.take(70)
        }
        showDialog(AlertDialog.Builder(this).setTitle("插入笔记引用")
            .setItems(labels.toTypedArray()) { _, i ->
                val id = options[i].str("id")
                val rev = options[i].str("rev")
                request(json("op" to "metadata", "id" to id)) { current ->
                    if (current.str("id") != id || current.str("kind") != "note" ||
                        current.optBoolean("locked") || current.optBoolean("deleted") ||
                        current.optBoolean("conflict") || rev.isBlank() || current.str("rev") != rev
                    ) toast("笔记已变更或不可用，请重新选择。")
                    else {
                        val label = labels[i].filterNot { it in "[]|\n\r" }
                        insert("[[$id|$label]]")
                    }
                }
            }.setNegativeButton("取消", null))
    }
}

/** Constructed only for ordinary notes. No table lookups while editing a protected note. */
internal class TableComponents(
    private val host: MainActivity,
    private val source: () -> String,
) {
    private val current = host.activeCheck()
    private val rail = host.row()
    val view = HorizontalScrollView(host).apply {
        isHorizontalScrollBarEnabled = false
        visibility = View.GONE
        setPadding(host.dp(6), host.dp(3), host.dp(6), host.dp(6))
        addView(rail)
    }
    private var visibleIds = emptyList<String>()
    private val refresh = Runnable { update() }

    fun schedule() {
        view.removeCallbacks(refresh)
        view.postDelayed(refresh, 200L)
    }

    fun update() {
        if (!current()) return
        val ids = embeddedTableIds(source())
        if (ids == visibleIds) return
        visibleIds = ids
        view.visibility = View.GONE
        rail.removeAllViews()
        if (ids.isEmpty()) return
        host.request(json("op" to "tables"), { message ->
            if (visibleIds == ids) {
                visibleIds = emptyList()
                host.toast(message)
            }
        }) { result ->
            if (visibleIds != ids || ids != embeddedTableIds(source())) {
                if (visibleIds == ids) visibleIds = emptyList()
                return@request
            }
            val tables = result.availableTables().associateBy { it.str("id") }
            for (id in ids) {
                val target = tables[id] ?: continue
                val title = if (id == LEDGER) "收支表" else target.tableTitle()
                if (rail.childCount != 0) rail.gap(7)
                rail.add(host.button(title) {
                    if (current()) host.deliverTable(target) { checkedId ->
                        if (current() && checkedId in embeddedTableIds(source())) host.goTables(checkedId)
                    }
                }.apply {
                    setCompoundDrawablesRelative(host.lineIcon("table", 18), null, null, null)
                    compoundDrawablePadding = host.dp(6)
                    maxWidth = host.dp(220)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    contentDescription = "打开表格 · $title"
                })
            }
            if (rail.childCount != 0) view.visibility = View.VISIBLE
        }
    }
}
