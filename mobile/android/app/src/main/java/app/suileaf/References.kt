package app.suileaf

import android.app.AlertDialog
import android.text.Spannable
import android.text.TextPaint
import android.text.TextUtils
import android.text.style.ClickableSpan
import android.view.View
import android.widget.HorizontalScrollView
import org.json.JSONObject

/** Mark only internal wiki links as interactive. They are resolved on tap, never during rendering. */
internal class PreviewReference(val target: String) : ClickableSpan() {
    var follow: ((String) -> Unit)? = null
    override fun onClick(widget: View) { follow?.invoke(target) }
    override fun updateDrawState(ds: TextPaint) { ds.color = Pine; ds.isUnderlineText = false }
}

internal fun bindPreviewLinks(text: CharSequence, follow: (String) -> Unit) {
    val spans = text as? Spannable ?: return
    for (span in spans.getSpans(0, spans.length, PreviewReference::class.java)) span.follow = follow
}

internal fun MainActivity.openLocalLink(target: String, note: JSONObject, privateNote: Boolean) {
    val value = target.trim()
    if (value.isEmpty()) return
    val vault = vaultId
    when {
        value.startsWith("table:") -> {
            if (privateNote) return toast("加锁笔记内不打开独立数据表。")
            val id = value.removePrefix("table:")
            if (tableEmbed(id) == null) return toast("链接无效")
            request(json("op" to "tables")) { tables ->
                val table = tables.availableTables().find { it.str("id") == id }
                if (table == null) toast("找不到这张表")
                else if (vaultId == vault && authForeground) deliverTable(table) { goTables(it) }
            }
        }
        value.startsWith("block:") -> {
            val id = note.optJSONObject("blockTargets")?.str(value.removePrefix("block:"))
            if (id.isNullOrBlank()) toast("这条引用尚未关联到本机笔记。")
            else openLocalNote(id, vault)
        }
        else -> openLocalNote(value, vault)
    }
}

private fun MainActivity.openLocalNote(target: String, vault: String) {
    if (!authForeground || vault.isBlank() || vaultId != vault) return
    request(json("op" to "resolveNoteLink", "target" to target, "vaultId" to vault)) { found ->
        if (authForeground && vault == vaultId) openDirectoryNote(found)
    }
}

internal fun MainActivity.openReferences(
    note: JSONObject, body: String, privateNote: Boolean, id: String?, rev: String?, unchanged: () -> Boolean
) {
    val vault = vaultId
    if (vault.isBlank()) return
    if (!privateNote && (id == null || rev == null)) return toast("写下内容后即可查看双向链接。")
    worker({
        val related = if (privateNote) json() else invokeCore(
            json("op" to "noteLinks", "id" to id, "rev" to rev, "vaultId" to vault))
        val extras = localLinks(body, includeTables = !privateNote).filter { privateNote || it.type != "note" }
        related to extras
    }) { (related, extras) ->
        if (!unchanged() || !authForeground || vault != vaultId) return@worker
        val choices = mutableListOf<Pair<String, () -> Unit>>()
        fun group(name: String, label: String) {
            for (item in related.optJSONArray(name).objects()) {
                val target = LinkTarget.read(item) ?: continue
                if (target.create || target.id == id) continue
                val where = target.path.takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty()
                choices.add("$label　${target.label}$where" to { openDirectoryNote(item) })
            }
        }
        group("incoming", "提到本文")
        group("outgoing", "本文引用")
        for (link in extras) {
            val kind = when (link.type) {
                "table" -> if (link.id == "ledger") "收支表" else "数据表"
                "block" -> "段落所属笔记"
                else -> "笔记"
            }
            val target = if (link.type == "note") link.id else "${link.type}:${link.id}"
            choices.add("$kind　${link.label.ifBlank { link.id.takeLast(8) }}" to {
                openLocalLink(target, note, privateNote)
            })
        }
        if (choices.isEmpty()) {
            toast(if (privateNote) "本文还没有引用。" else "暂无双向链接。在正文输入 [[ 可搜索笔记和日期。")
            return@worker
        }
        showDialog(AlertDialog.Builder(this).setTitle(if (privateNote) "本文引用" else "双向链接")
            .setIcon(lineIcon("link"))
            .setItems(choices.map { it.first }.toTypedArray()) { _, index ->
                if (authForeground && vault == vaultId && unchanged()) choices[index].second()
            }.setNegativeButton("关闭", null))
    }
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
