package app.suileaf

import org.json.JSONObject

internal enum class FindScope(val label: String, val key: String) {
    ALL("全部", "all"), NOTES("笔记", "notes"), JOURNAL("日记", "journal"),
    FAVORITE("收藏", "favorite"), TABLES("表格", "tables")
}

internal data class FindTarget(
    val id: String, val revision: String, val title: String, val details: String,
    val glyph: String, val symbol: String, val table: Boolean
) {
    fun matches(note: JSONObject) = !table && availableNote(note, id, revision)

    fun tableRef() = json("kind" to "table", "id" to id, "rev" to revision)
}

internal class FindQuery(val vault: String, val text: String, val scope: FindScope) {
    val shortcuts get() = text.isBlank() && scope == FindScope.ALL

    fun load(core: (JSONObject) -> JSONObject): List<FindTarget> {
        require(vault.isNotBlank())
        val term = text.trim()
        if (term.toByteArray().size > 1024) throw CoreFailure("搜索内容过长，请缩短后重试。")
        val results = mutableListOf<FindTarget>()
        if (scope != FindScope.TABLES) {
            val rows = core(json("op" to "quickFind", "query" to term,
                "scope" to scope.key, "vaultId" to vault)).optJSONArray("items").objects()
            for (note in rows) {
                val id = note.str("id")
                val rev = note.str("rev")
                if (!availableNote(note, id, rev)) continue
                val day = note.str("date")
                val secondary = note.str("snippet").ifEmpty {
                    listOf(day, note.str("path")).filter { it.isNotEmpty() }.joinToString(" · ")
                }
                results.add(FindTarget(id, rev, note.str("title").ifBlank { "未命名文档" },
                    secondary, safeNoteIcon(note.str("icon")), if (day.isEmpty()) "note" else "calendar", false))
                if (shortcuts && results.size == 12) break
            }
        }
        if (scope == FindScope.TABLES || scope == FindScope.ALL && term.isNotEmpty()) {
            val status = core(json("op" to "status"))
            if (status.str("vaultId") != vault || !status.optBoolean("unlocked"))
                throw CoreFailure("笔记库已切换，请重新搜索。")
            for (table in core(json("op" to "tables")).availableTables()) {
                val tags = table.optJSONArray("tags")
                val id = table.str("id")
                val path = table.str("path")
                val title = table.tableTitle()
                if (!tableMatches(term, id, title, path, List(tags?.length() ?: 0) { tags?.optString(it).orEmpty() }))
                    continue
                results.add(FindTarget(id, table.str("rev"), title, path, "", "table", true))
            }
        }
        return results
    }
}

internal sealed interface FindRow {
    data class Heading(val title: String) : FindRow
    data class Result(val target: FindTarget) : FindRow
    data object NewNote : FindRow
    data object Today : FindRow
}

/** A new query immediately revokes both previous responses and previous row taps. */
internal class FindSession(private val vault: String) {
    @Volatile private var query: FindQuery? = null
    var rows: List<FindRow> = emptyList()
        private set
    var selected = -1
        private set

    fun start(text: String, scope: FindScope): FindQuery {
        val next = FindQuery(vault, text, scope)
        query = next
        display(next, emptyList())
        return next
    }

    // 任务等待 Rust 串行线程时，用户可能已经切换范围或关闭了搜索。
    fun pending(event: FindQuery): Boolean = query === event

    fun accept(event: FindQuery, current: String, results: List<FindTarget>): Boolean {
        if (query !== event || current != vault || vault.isBlank()) return false
        display(event, results)
        return true
    }

    private fun display(event: FindQuery, results: List<FindTarget>) {
        val saved = if (event.shortcuts && rows.getOrNull(selected) == FindRow.Today) FindRow.Today else null
        rows = buildList {
            if (event.shortcuts) {
                add(FindRow.Heading("快捷操作"))
                add(FindRow.NewNote)
                add(FindRow.Today)
            }
            if (results.isNotEmpty()) {
                if (event.shortcuts) add(FindRow.Heading("最近编辑"))
                results.forEach { add(FindRow.Result(it)) }
            }
        }
        selected = if (saved != null) rows.indexOf(saved) else rows.indexOfFirst { it !is FindRow.Heading }
    }

    fun move(step: Int) {
        require(step == 1 || step == -1)
        if (rows.isEmpty()) return
        var i = selected
        do {
            i = Math.floorMod(i + step, rows.size)
        } while (rows[i] is FindRow.Heading && i != selected)
        selected = i
    }

    fun close() {
        query = null
        rows = emptyList()
        selected = -1
    }
}
