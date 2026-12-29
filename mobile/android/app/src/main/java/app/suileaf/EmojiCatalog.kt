package app.suileaf

internal data class EmojiEntry(val category: String, val glyph: String, val keywords: String)

/** 只缓存随包附带的图标。检索不保存输入，也不拆开肤色、变体选择符或合字。 */
internal class EmojiCatalog private constructor(private val entries: List<EmojiEntry>) {
    private val sections = entries.groupBy { it.category }
        .mapValues { (_, rows) -> rows.distinctBy { it.glyph } }
    val categories = sections.keys.toList()

    fun search(category: String, query: String): List<EmojiEntry> {
        val input = query.trim()
        if (input.isEmpty()) return sections[category].orEmpty()
        val words = input.split(spaces)
        // 先匹配再去重，确保同一个图标在不同分类下的别名都可以查到。
        return entries.filter { entry ->
            words.all { word ->
                entry.keywords.contains(word, ignoreCase = true) ||
                    entry.category.contains(word, ignoreCase = true) || entry.glyph.contains(word)
            }
        }.distinctBy { it.glyph }
    }

    companion object {
        private val spaces = Regex("\\s+")

        fun read(lines: Sequence<String>): EmojiCatalog {
            val entries = lines.mapNotNull { line ->
                val cells = line.removePrefix("\uFEFF").split('\t', limit = 4)
                if (cells.size != 3) return@mapNotNull null
                val (category, glyph, keywords) = cells.map { it.trim() }
                if (category.isEmpty() || glyph.isEmpty() || keywords.isEmpty() ||
                    glyph.any { it.isWhitespace() || it.isISOControl() || it == '\uFFFD' }
                ) return@mapNotNull null
                EmojiEntry(category, glyph, keywords)
            }.toList()
            // 稳定排列，常用置顶，其余分类和图标沿用清单中的顺序。
            return EmojiCatalog(entries.sortedBy { it.category != "常用" })
        }
    }
}

private val oneGlyph = Regex("\\X")

/** A title icon is one grapheme. A synced value must not insert controls or override bidi order. */
internal fun safeNoteIcon(value: String): String {
    if (value.length > 64 || value.isBlank() || value.any {
        it.isISOControl() || it.isWhitespace() || it == '\uFFFD' ||
            (Character.getType(it) == Character.FORMAT.toInt() && it != '\u200D')
    }) return ""
    if (value.codePoints().anyMatch { it in 0xD800..0xDFFF }) return ""
    return if (oneGlyph.matches(value)) value else ""
}

/** Pre-tree SiYuan imports kept hexadecimal sequences. Decode for rendering only. */
internal fun noteIcon(note: org.json.JSONObject): String {
    val value = note.str("icon")
    if (value.length !in 2..128 || !note.isNull("sourceIcon") || note.isNull("siyuanId") ||
        value.any { it !in "0123456789abcdefABCDEF-" }) return safeNoteIcon(value)
    val decoded = buildString {
        for (part in value.split('-')) {
            if (part.length !in 1..6) return ""
            val cp = part.toIntOrNull(16) ?: return ""
            if (!Character.isValidCodePoint(cp) || cp in 0xD800..0xDFFF) return ""
            appendCodePoint(cp)
        }
    }
    if (decoded.all { it.code < 128 }) return ""
    return safeNoteIcon(decoded)
}
