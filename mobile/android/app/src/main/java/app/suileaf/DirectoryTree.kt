package app.suileaf

/** A blank document ID denotes a table or a legacy entry without a usable ID. */
internal data class DirectoryRecord(
    val path: String, val id: String = "", val parentId: String = ""
)

internal sealed interface DirectoryLine {
    val depth: Int
    data class Folder(val path: String, override val depth: Int) : DirectoryLine
    data class Item(val index: Int, override val depth: Int) : DirectoryLine
}

private fun displayPath(path: String): String =
    path.split('/').filter(String::isNotBlank).joinToString("/")

internal fun expandPath(path: String, expanded: MutableSet<String>) {
    var prefix = displayPath(path)
    while (prefix.isNotEmpty()) {
        expanded.add(prefix)
        prefix = prefix.substringBeforeLast('/', "")
    }
}

/** Immutable index of one readable sidebar snapshot. Paths group books, IDs link documents. */
internal class DirectoryTree(notebooks: List<String>, private val records: List<DirectoryRecord>) {
    private val byId = HashMap<String, Int>()
    private val parents = IntArray(records.size) { -1 }
    private val children = HashMap<Int, MutableList<Int>>()
    private val roots = HashMap<String, MutableList<Int>>()
    private val folders = HashMap<String, MutableSet<String>>()

    init {
        records.forEachIndexed { index, record ->
            if (record.id.isNotBlank() && byId.put(record.id, index) != null) byId[record.id] = -1
        }
        records.forEachIndexed { index, record ->
            val parent = find(record.parentId)
            if (parent != null && find(record.id) == index && records[parent].path == record.path) {
                parents[index] = parent
            }
        }
        detachCycles()
        notebooks.forEach { addFolder(displayPath(it)) }
        records.forEachIndexed { index, record ->
            val parent = parents[index]
            if (parent < 0) {
                val path = displayPath(record.path)
                addFolder(path)
                roots.getOrPut(path) { mutableListOf() }.add(index)
            } else children.getOrPut(parent) { mutableListOf() }.add(index)
        }
    }

    private fun addFolder(path: String) {
        var child = path
        while (child.isNotEmpty()) {
            val parent = child.substringBeforeLast('/', "")
            if (!folders.getOrPut(parent) { sortedSetOf() }.add(child)) break
            child = parent
        }
    }

    // An imported cycle has no root. Expose each member independently without
    // flattening normal children pointing at it. No call-stack depth limit.
    private fun detachCycles() {
        val seen = IntArray(records.size) { -1 }
        for (start in parents.indices) {
            var i = start
            while (i >= 0 && seen[i] < 0) {
                seen[i] = start
                i = parents[i]
            }
            if (i < 0 || seen[i] != start) continue
            while (i >= 0) {
                val next = parents[i]
                parents[i] = -1
                i = next
            }
        }
    }

    private fun find(id: String) = byId[id]?.takeIf { it >= 0 }

    fun hasChildren(index: Int) = index in children

    /** Reveal a saved note without ever guessing a hidden ancestor's name. */
    fun reveal(id: String, books: MutableSet<String>, documents: MutableSet<String>): String? {
        val index = find(id) ?: return null
        val path = displayPath(records[index].path)
        expandPath(path, books)
        var parent = parents[index]
        while (parent >= 0) {
            documents.add(records[parent].id)
            parent = parents[parent]
        }
        return path
    }

    fun lines(books: Set<String>, documents: Set<String>): List<DirectoryLine> {
        val stack = ArrayDeque<DirectoryLine>()
        val result = mutableListOf<DirectoryLine>()
        fun appendItems(indices: List<Int>?, depth: Int) {
            for (index in indices.orEmpty().asReversed()) stack.addLast(DirectoryLine.Item(index, depth))
        }
        fun appendBranch(path: String, depth: Int) {
            appendItems(roots[path], depth)
            for (child in folders[path].orEmpty().toList().asReversed()) {
                stack.addLast(DirectoryLine.Folder(child, depth))
            }
        }
        appendBranch("", 0)
        while (stack.isNotEmpty()) {
            val line = stack.removeLast()
            result.add(line)
            when (line) {
                is DirectoryLine.Folder -> if (line.path in books) appendBranch(line.path, line.depth + 1)
                is DirectoryLine.Item -> if (records[line.index].id in documents) {
                    appendItems(children[line.index], line.depth + 1)
                }
            }
        }
        return result
    }
}

internal fun directoryTitle(title: String, date: String, firstLine: String): String {
    if (title.isNotBlank() && title != date) return title
    if (date.isBlank()) return firstLine
    return localizedNoteDay(date)
}
