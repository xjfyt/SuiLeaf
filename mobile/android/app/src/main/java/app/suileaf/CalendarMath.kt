package app.suileaf

import java.time.LocalDate
import java.time.YearMonth

/** Monday-first grid. Extra days are blank and never create journal entries. */
internal fun dayCells(month: YearMonth): List<LocalDate?> {
    val leading = month.atDay(1).dayOfWeek.value - 1
    val slots = ((leading + month.lengthOfMonth() + 6) / 7) * 7
    return List(slots) { index ->
        val day = index + 1 - leading
        if (day in 1..month.lengthOfMonth()) month.atDay(day) else null
    }
}

internal fun countDays(dates: List<String>, month: YearMonth): Map<LocalDate, Int> =
    dates.asSequence()
        .filter { it.startsWith("$month-") }
        .mapNotNull { runCatching { LocalDate.parse(it) }.getOrNull() }
        .groupingBy { it }.eachCount()

internal fun withinPath(path: String, parent: String): Boolean =
    parent.isEmpty() || path == parent || path.startsWith("$parent/")

internal fun nextFolders(paths: List<String>, parent: String): List<String> {
    val prefix = if (parent.isBlank()) "" else "$parent/"
    return paths.asSequence().filter { withinPath(it, parent) && it != parent }
        .map { it.removePrefix(prefix).substringBefore('/') }
        .filter(String::isNotEmpty).distinct().sorted().toList()
}

internal sealed interface DirectoryLine {
    val depth: Int
    data class Folder(val path: String, override val depth: Int) : DirectoryLine
    data class Item(val index: Int, override val depth: Int) : DirectoryLine
}

/** A notebook name is a single virtual path segment, never a filesystem location. */
internal fun notebookPath(parent: String, input: String): String? {
    val name = input.trim()
    if (name.isEmpty() || name == "." || name == ".." ||
        name.any { it == '/' || it == '\\' || it.isISOControl() }) return null
    return if (parent.isEmpty()) name else "$parent/$name"
}

/**
 * Combine explicit (including empty) notebooks with folders inferred from unlocked records.
 * Build only visible branches, keep record order within a folder and avoid recursive calls
 * for arbitrarily deep imported paths. The caller indexes its own current snapshot.
 */
internal fun directoryLines(
    notebooks: List<String>, paths: List<String>, expanded: Set<String>
): List<DirectoryLine> {
    fun displayPath(path: String) = path.split('/').filter(String::isNotBlank).joinToString("/")
    val places = paths.map(::displayPath)
    val folders = (notebooks.map(::displayPath) + places).distinct()
    val groups = places.indices.groupBy { places[it] }
    val stack = ArrayDeque<DirectoryLine>()
    val result = mutableListOf<DirectoryLine>()
    fun appendBranch(parent: String, depth: Int) {
        for (i in groups[parent].orEmpty().asReversed()) stack.addLast(DirectoryLine.Item(i, depth))
        for (child in nextFolders(folders, parent).asReversed()) {
            val path = if (parent.isEmpty()) child else "$parent/$child"
            stack.addLast(DirectoryLine.Folder(path, depth))
        }
    }
    appendBranch("", 0)
    while (stack.isNotEmpty()) {
        val line = stack.removeLast()
        result.add(line)
        if (line is DirectoryLine.Folder && line.path in expanded) appendBranch(line.path, line.depth + 1)
    }
    return result
}

internal fun tableMatches(
    query: String, id: String, title: String, path: String, tags: List<String>
): Boolean {
    val keyword = query.trim()
    return keyword.isEmpty() || title.contains(keyword, ignoreCase = true) ||
        path.contains(keyword, ignoreCase = true) || "表格笔记".contains(keyword) ||
        id == "ledger" && listOf("收支流水", "记账", "账本").any { it.contains(keyword) } ||
        tags.any { it.contains(keyword, ignoreCase = true) }
}
