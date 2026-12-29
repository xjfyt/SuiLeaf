package app.suileaf

import org.json.JSONObject
import java.time.LocalDate

/** The caller rechecks the exact editor state before applying a completion. */
internal data class LinkPrompt(
    val start: Int, val caret: Int, val end: Int, val query: String, val serial: Long
) {
    companion object {
        // Keep the edit callback bounded even on large imports. Fence detection runs on the worker.
        fun at(source: String, anchor: Int, caret: Int, serial: Long): LinkPrompt? {
            if (anchor != caret || caret !in 2..source.length) return null
            val low = maxOf(1, caret - 129)
            for (i in caret - 1 downTo low) {
                val close = when (source[i]) {
                    '[' -> ']'
                    '【' -> '】'
                    '［' -> '］'
                    ']', '】', '］', '\r', '\n', '|', '`' -> return null
                    else -> continue
                }
                if (source[i - 1] != source[i] || source.getOrNull(i - 2) == '!') return null
                val query = source.substring(i + 1, caret)
                if (query.startsWith("table:") || query.startsWith("block:")) return null
                // Editing the middle of an existing link must not leave a dangling title or alias.
                if (source.getOrNull(caret) != close) {
                    val limit = caret + minOf(512, source.length - caret)
                    for (next in caret until limit) {
                        when (source[next]) {
                            '\n', '\r', '[', '【', '［' -> break
                            close, '|' -> return null
                        }
                    }
                }
                var end = caret
                while (end < caret + 2 && source.getOrNull(end) == close) end++
                return LinkPrompt(i - 1, caret, end, query, serial)
            }
            return null
        }
    }

    /** Ignore escaped text, fenced examples, indented code and inline backticks. */
    fun inProse(source: String): Boolean {
        var slash = start
        while (slash > 0 && source[slash - 1] == '\\') slash--
        if ((start - slash) % 2 != 0) return false
        var offset = 0
        var fence = ' '
        var width = 0
        while (offset <= start) {
            val end = source.indexOf('\n', offset).let { if (it in offset until start) it else start }
            var i = offset
            while (i < end && source[i] == ' ' && i - offset < 4) i++
            val mark = source.getOrNull(i)
            val indented = i - offset == 4 || mark == '\t'
            if (!indented && (mark == '`' || mark == '~')) {
                val from = i
                while (i < end && source[i] == mark) i++
                if (width == 0 && i - from >= 3) {
                    fence = mark
                    width = i - from
                } else if (width > 0 && mark == fence && i - from >= width &&
                    (i until end).all { source[it].isWhitespace() }) width = 0
            }
            if (end == start) {
                if (width != 0 || indented) return false
                var ticks = 0
                var at = offset
                while (at < start) when {
                    source[at] == '\\' && ticks == 0 -> at += 2
                    source[at] != '`' -> at++
                    else -> {
                        val from = at
                        while (at < start && source[at] == '`') at++
                        if (ticks == 0) ticks = at - from else if (ticks == at - from) ticks = 0
                    }
                }
                return ticks == 0
            }
            offset = end + 1
        }
        return false
    }

    fun replacement(markdown: String): MarkdownEdit {
        val cursor = start + markdown.length
        return MarkdownEdit(start, end, markdown, cursor, cursor)
    }
}

/** A local note target or a proposed day. Never forward a document-supplied URL to Android. */
internal data class LinkTarget(
    val id: String, val rev: String, val title: String, val path: String, val date: String,
    val create: Boolean
) {
    val label get() = if (create) "新建日记 · $date" else title.ifBlank { date.ifBlank { "未命名文档" } }

    companion object {
        fun read(item: JSONObject): LinkTarget? {
            if (item.str("kind", "note") != "note") return null
            if (item.optBoolean("locked") || item.optBoolean("deleted") || item.optBoolean("conflict")) return null
            val id = item.str("id")
            val rev = item.str("rev")
            val date = item.str("date")
            val create = item.optBoolean("create")
            if (create) {
                if (id.isNotEmpty() || rev.isNotEmpty() ||
                    runCatching { LocalDate.parse(date).toString() }.getOrNull() != date) return null
            } else if (id.isBlank() || rev.isBlank()) return null
            return LinkTarget(id, rev, item.str("title"), item.str("path"), date, create)
        }
    }

    fun command(vault: String): JSONObject {
        require(vault.isNotBlank())
        return if (create) json("op" to "createDailyLink", "vaultId" to vault, "date" to date)
        else json("op" to "resolveNoteLink", "vaultId" to vault, "target" to id)
    }

    fun checkedMarkdown(response: JSONObject): String {
        val target = read(response)
        if (target == null || target.create ||
            (if (create) target.date != date else target.id != id || target.rev != rev))
            throw CoreFailure("目标笔记已变化，请重新选择。")
        val markdown = response.str("markdown")
        if (!markdown.startsWith("[[" + target.id + "|") || !markdown.endsWith("]]") ||
            '\n' in markdown || '\r' in markdown) throw CoreFailure("笔记链接无效")
        return markdown
    }
}

internal data class LinkOrigin(
    val vault: String, val id: String, val rev: String, val date: String, val today: String,
    val prompt: LinkPrompt
) {
    fun query() = json("op" to "linkSuggestions", "vaultId" to vault, "today" to today,
        "query" to prompt.query, "excludeId" to id.ifBlank { null })

    /** Recheck the saved source on the serial worker, in particular before creating a new day. */
    fun resolve(entry: LinkTarget, current: () -> Boolean, core: (JSONObject) -> JSONObject): String {
        if (!current()) throw CoreFailure("链接插入已取消。")
        if (id.isBlank() || !availableNote(core(json("op" to "metadata", "id" to id)), id, rev))
            throw CoreFailure("来源笔记已变化，请核对后重试。")
        if (!current()) throw CoreFailure("链接插入已取消。")
        return entry.checkedMarkdown(core(entry.command(vault)))
    }

    fun targets(response: JSONObject): List<LinkTarget> = response.optJSONArray("items").objects()
        .mapNotNull(LinkTarget::read)
        .filter { if (it.create) it.date != date else it.id != id }
        .take(16)
}
