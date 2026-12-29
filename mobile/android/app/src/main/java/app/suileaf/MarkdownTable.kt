package app.suileaf

private val ruleCell = Regex(""":?-{3,}:?""")
private val codeFence = Regex("""^ {0,3}(\x60{3,}|~{3,}).*$""")

private fun nextFence(line: String, current: String?): String? {
    val token = codeFence.matchEntire(line)?.groupValues?.get(1) ?: return current
    if (current == null) return token
    return if (token.startsWith(current) && token == line.trim()) null else current
}

/** Only remove an isolated embed line. The table itself and all other references survive. */
internal fun removeTableEmbed(source: String, target: EditorTarget): MarkdownEdit? {
    if ("![[table:" !in source || target.anchor !in 0..source.length || target.caret !in 0..source.length) return null
    val start = source.lastIndexOf('\n', minOf(target.anchor, target.caret) - 1) + 1
    val end = source.indexOf('\n', start).let { if (it < 0) source.length else it + 1 }
    if (maxOf(target.anchor, target.caret) > end) return null
    val line = source.substring(start, end)
    if (line.startsWith("    ") || line.startsWith('\t')) return null
    val token = line.trim()
    if (!token.startsWith("![[table:") || !token.endsWith("]]") ||
        token.indexOf("]]") != token.length - 2 || embeddedTableIds(token).size != 1) return null
    var fence: String? = null
    for (prior in source.substring(0, start).lineSequence()) fence = nextFence(prior, fence)
    return if (fence == null) MarkdownEdit(start, end, "", start, start) else null
}

/** Keep escape sequences in the source. A wiki-link alias is part of its cell. */
private data class PipeRow(val values: List<String>, val starts: List<Int>)

private fun pipeRow(line: String): PipeRow? {
    if ('|' !in line || line.startsWith("    ") || line.startsWith('\t')) return null
    val values = mutableListOf<String>()
    val starts = mutableListOf<Int>()
    var start = 0
    fun cell(end: Int) {
        starts.add(start)
        values.add(line.substring(start, end).trim())
    }
    var i = 0
    var link = false
    while (i < line.length) {
        when {
            line[i] == '\\' -> i++
            line.startsWith("[[", i) -> link = true
            line.startsWith("]]", i) -> link = false
            !link && line[i] == '|' -> {
                if (start > 0 || line.substring(0, i).isNotBlank()) cell(i)
                if (values.size > 64) return null
                start = i + 1
            }
        }
        i++
    }
    if (link || start == 0) return null
    if (line.substring(start).isNotBlank()) cell(line.length)
    return if (values.size in 1..64) PipeRow(values, starts) else null
}

/** The delimiter is ordinary GFM. All columns must opt in to fixed widths together. */
internal data class MarkdownGrid(val rows: List<List<String>>, val rules: List<String>) {
    val widths = rules.map { it.trim(':').length }.takeIf { counts -> counts.all { it in 6..100 } }

    companion object {
        fun read(lines: List<String>, first: Int): MarkdownGrid? {
            if (first + 1 >= lines.size || '|' !in lines[first]) return null
            val rules = pipeRow(lines[first + 1])?.values ?: return null
            if (rules.any { !ruleCell.matches(it) }) return null
            val header = pipeRow(lines[first])?.values ?: return null
            if (header.size != rules.size) return null
            val rows = mutableListOf(header)
            var i = first + 2
            while (i < lines.size) {
                val cells = pipeRow(lines[i])?.values ?: break
                if (cells.size > header.size) break
                // Leave the next table intact, including its header.
                if (i + 1 < lines.size && '-' in lines[i + 1]) {
                    val next = pipeRow(lines[i + 1])?.values
                    if (next?.size == cells.size && next.all { ruleCell.matches(it) }) break
                }
                rows.add(cells)
                i++
            }
            return MarkdownGrid(rows, rules)
        }
    }
}

private fun List<String>.pipeLine() = joinToString(" | ", "| ", " |")

internal fun insertMarkdownGrid(source: CharSequence, target: EditorTarget, rows: Int, columns: Int): MarkdownEdit {
    require(rows in 1..20 && columns in 1..12)
    val selected = markdownEdit(source, target.anchor, target.caret, "")
    val value = selected.replacement
    // Complex selections remain untouched below the new table.
    val useSelection = value.isNotBlank() && value.none { it in "|\r\n\\" }
    val heading = if (useSelection) value else "项目"
    val newline = if ("\r\n" in source) "\r\n" else "\n"
    val text = buildString {
        if (selected.start > 0 && source[selected.start - 1] != '\n') append(newline)
        append(List(columns) { if (it == 0) heading else "列" + (it + 1) }.pipeLine()).append(newline)
        append(List(columns) { "---" }.pipeLine())
        repeat(rows) { append(newline).append(List(columns) { "" }.pipeLine()) }
        append(newline)
    }
    val mark = selected.start + text.indexOf('|') + 2
    return MarkdownEdit(selected.start, if (useSelection) selected.end else selected.start,
        text, mark, mark + heading.length)
}

internal class MarkdownTable private constructor(
    val grid: MarkdownGrid,
    val row: Int,
    val column: Int,
    private val offsets: List<Int>,
    private val delimiter: String,
    private val target: EditorTarget,
    private val trailingLineBreak: Boolean,
    private val newline: String,
    private val indent: String,
) {
    companion object {
        fun at(source: String, target: EditorTarget): MarkdownTable? {
            if ('|' !in source || target.anchor !in 0..source.length || target.caret !in 0..source.length) return null
            val lines = source.lines()
            val offsets = IntArray(lines.size)
            for (i in 1 until lines.size) {
                val end = offsets[i - 1] + lines[i - 1].length
                offsets[i] = end + if (source.startsWith("\r\n", end)) 2 else 1
            }
            var fence: String? = null
            var i = 0
            while (i < lines.size && offsets[i] <= minOf(target.anchor, target.caret)) {
                val before = fence
                fence = nextFence(lines[i], before)
                if (before != null || fence != null) {
                    i++
                    continue
                }
                val grid = MarkdownGrid.read(lines, i)
                if (grid == null) {
                    i++
                    continue
                }
                val last = i + grid.rows.size
                val end = offsets[last] + lines[last].length
                if (maxOf(target.anchor, target.caret) <= end) {
                    val line = (i..last).last { offsets[it] <= target.caret }
                    val hit = pipeRow(lines[line]) ?: return null
                    val column = hit.starts.indexOfLast { it <= target.caret - offsets[line] }.coerceAtLeast(0)
                    val newline = source.substring(offsets[i] + lines[i].length, offsets[i + 1])
                    return MarkdownTable(grid, (line - i - 1).coerceAtLeast(0), column,
                        offsets.slice(i..last) + offsets.getOrElse(last + 1) { end },
                        lines[i + 1], target, last < lines.lastIndex, newline, lines[i].takeWhile { it == ' ' })
                }
                i = last + 1
            }
            return null
        }
    }

    private val start get() = offsets.first()
    private val end get() = offsets.last()

    fun remove() = MarkdownEdit(start, end, "", start, start)

    fun width(units: Int?): MarkdownEdit {
        require(units == null || units in 6..100)
        var columnIndex = 0
        val line = Regex("-+").replace(delimiter) {
            val i = columnIndex++
            val size = when {
                units == null -> 3
                i == column -> units
                else -> grid.widths?.get(i) ?: 16
            }
            "-".repeat(size)
        }
        val from = offsets[1]
        val to = from + delimiter.length
        fun move(position: Int) = if (position >= to) position + line.length - delimiter.length
            else minOf(position, from + line.length)
        return MarkdownEdit(from, to, line, move(target.anchor), move(target.caret))
    }

    fun changeRow(add: Boolean): MarkdownEdit {
        require(add || row > 0)
        val at = offsets[row + 2]
        if (!add) {
            val from = offsets[row + 1]
            return MarkdownEdit(from, at, "", from, from)
        }
        val prefix = if (at == end && !trailingLineBreak) newline else ""
        val line = prefix + indent + List(grid.rules.size) { "" }.pipeLine() + newline
        val caret = at + prefix.length + indent.length + 2 + column * 3
        return MarkdownEdit(at, at, line, caret, caret)
    }

    fun changeColumn(add: Boolean): MarkdownEdit {
        require(add || grid.rules.size > 1)
        fun change(values: List<String>, newCell: String) = values.toMutableList().apply {
            while (size < grid.rules.size) add("")
            if (add) add(column + 1, newCell) else removeAt(column)
        }
        val rows = grid.rows.mapIndexed { i, values -> change(values, if (i == 0) "新列" else "") }
        val rules = change(grid.rules, "-".repeat(if (grid.widths == null) 3 else 16))
        val focusCol = if (add) column + 1 else minOf(column, rules.lastIndex)
        var caret = start
        val text = buildString {
            rows.forEachIndexed { index, cells ->
                if (index > 0) append(newline)
                append(indent)
                if (index == row) caret = start + length + 2 + cells.take(focusCol).sumOf { it.length + 3 }
                append(cells.pipeLine())
                if (index == 0) append(newline).append(indent).append(rules.pipeLine())
            }
            if (trailingLineBreak) append(newline)
        }
        return MarkdownEdit(start, end, text, caret, caret)
    }
}
