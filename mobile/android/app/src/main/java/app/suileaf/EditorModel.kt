package app.suileaf

/** All offsets are UTF-16 code units, as used by EditText. */
internal data class MarkdownEdit(
    val start: Int, val end: Int, val replacement: String,
    val selectionStart: Int, val selectionEnd: Int,
)

internal fun markdownEdit(
    source: CharSequence, anchor: Int, caret: Int,
    prefix: String, suffix: String = "", placeholder: String = "",
    block: Boolean = false,
): MarkdownEdit {
    var start = minOf(anchor, caret).coerceIn(0, source.length)
    var end = maxOf(anchor, caret).coerceIn(0, source.length)
    fun splitsPair(i: Int) = i in 1 until source.length &&
        source[i].isLowSurrogate() && source[i - 1].isHighSurrogate()
    if (splitsPair(start)) {
        if (start == end) start++ else start--
    }
    if (splitsPair(end)) end++
    val selected = source.subSequence(start, end).toString().ifEmpty { placeholder }
    val left = if (block && start > 0 && source[start - 1] != '\n') "\n$prefix" else prefix
    val right = if (block && end < source.length && source[end] != '\n') "$suffix\n" else suffix
    val selection = start + left.length
    return MarkdownEdit(start, end, left + selected + right, selection, selection + selected.length)
}

/** Only the serial bridge worker advances this cursor, even for background flushes. */
internal class EditorRevision(var id: String?, var rev: String?) {
    var saved = 0L
        private set

    fun accept(serial: Long, newId: String, newRev: String) {
        require(serial > saved && newId.isNotBlank() && newRev.isNotBlank()) { "保存回执无效" }
        require(id == null || id == newId) { "保存对象不一致" }
        id = newId
        rev = newRev
        saved = serial
    }
}

internal data class LocalLink(val type: String, val id: String, val label: String)

private const val LOCAL_ID = """[a-zA-Z0-9_-]{1,128}"""
private val localId = Regex(LOCAL_ID)
private val reference = Regex("""!?\[\[(?:(table|block):)?($LOCAL_ID)(?:\|([^\]\r\n]{0,256}))?\]\]""")
private val embeddedTable = Regex("""!\[\[table:($LOCAL_ID)(?:\|[^\]\r\n]{0,256})?\]\]""")
private val tableTarget = Regex("""\[\[table:$LOCAL_ID(?:\||\]\])""")

internal fun tableEmbed(id: String): String? = if (localId.matches(id)) "![[table:$id]]" else null

/** Check the whole source before protection, even when the link list is truncated. */
internal fun refersToTable(markdown: String): Boolean =
    "[[table:" in markdown && tableTarget.containsMatchIn(markdown)

internal fun embeddedTableIds(markdown: String): List<String> =
    if ("![[table:" !in markdown) emptyList()
    else embeddedTable.findAll(markdown).map { it.groupValues[1] }.distinct().take(128).toList()

/** Bounded labels, identifiers and result count for large imports. */
internal fun localLinks(markdown: String, includeTables: Boolean = true): List<LocalLink> =
    reference.findAll(markdown)
        .filter { includeTables || it.groupValues[1] != "table" }
        .map { match ->
            val (kind, id, label) = match.destructured
            LocalLink(kind.ifBlank { "note" }, id, label)
        }
        .distinctBy { it.type to it.id }
        .take(128)
        .toList()

internal fun localizedNoteDay(value: String): String = runCatching {
    val date = java.time.LocalDate.parse(value)
    "${date.year}年${date.monthValue}月${date.dayOfMonth}日"
}.getOrDefault(value)
