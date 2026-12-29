package app.suileaf

/** A blank document ID denotes a table or a legacy entry without a usable ID. */
internal data class DirectoryRecord(
    val path: String, val id: String = "", val parentId: String = "",
    val treeOrder: Int = Int.MAX_VALUE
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
internal class DirectoryTree(
    notebooks: List<String>, private val records: List<DirectoryRecord>, bookOrder: List<String> = emptyList()
) {
    private val byId = HashMap<String, Int>()
    private val parents = IntArray(records.size) { -1 }
    private val children = HashMap<Int, MutableList<Int>>()
    private val roots = HashMap<String, MutableList<Int>>()
    private val folders = HashMap<String, MutableSet<String>>()
    private val folderRanks = bookOrder.withIndex().associate { it.value to it.index }
    private val folderOrder = compareBy<String> { folderRanks[it] ?: Int.MAX_VALUE }.thenBy { it }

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
        // Keep source indices intact for selection. Stable ties retain the order from older cores.
        val byOrder = compareBy<Int> { records[it].treeOrder }
        roots.values.forEach { it.sortWith(byOrder) }
        children.values.forEach { it.sortWith(byOrder) }
    }

    private fun addFolder(path: String) {
        var child = path
        while (child.isNotEmpty()) {
            val parent = child.substringBeforeLast('/', "")
            if (!folders.getOrPut(parent) { sortedSetOf(folderOrder) }.add(child)) break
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

    /** Ascend the real tree, not visual indentation (which is capped on narrow screens). */
    private fun parent(line: DirectoryLine): DirectoryLine? = when (line) {
        is DirectoryLine.Folder -> line.path.substringBeforeLast('/', "").takeIf { it.isNotEmpty() }
            ?.let { DirectoryLine.Folder(it, line.depth - 1) }
        is DirectoryLine.Item -> {
            val owner = parents[line.index]
            if (owner >= 0) DirectoryLine.Item(owner, line.depth - 1)
            else displayPath(records[line.index].path).takeIf { it.isNotEmpty() }
                ?.let { DirectoryLine.Folder(it, line.depth - 1) }
        }
    }

    fun neighbor(line: DirectoryLine, direction: Int): DirectoryLine? {
        val owner = parent(line)
        return when (line) {
            is DirectoryLine.Folder -> {
                val paths = folders[(owner as? DirectoryLine.Folder)?.path.orEmpty()]?.toList() ?: return null
                paths.getOrNull(paths.indexOf(line.path) + direction)?.let { DirectoryLine.Folder(it, line.depth) }
            }
            is DirectoryLine.Item -> {
                val group = when (owner) {
                    is DirectoryLine.Item -> children[owner.index]
                    is DirectoryLine.Folder -> roots[owner.path]
                    null -> roots[""]
                } ?: return null
                group.getOrNull(group.indexOf(line.index) + direction)?.takeIf { records[it].id.isNotBlank() }
                    ?.let { DirectoryLine.Item(it, line.depth) }
            }
        }
    }

    /** Distinguish identically named diary days while keeping deep imports linear in size. */
    fun noteTrail(line: DirectoryLine.Item): List<DirectoryLine.Item> =
        generateSequence(line) { parent(it) as? DirectoryLine.Item }.take(4).toList().asReversed()

    fun drop(source: DirectoryLine, target: DirectoryLine, fraction: Float): String? {
        if (source == target || fraction !in 0f..1f) return null
        if (source is DirectoryLine.Folder && target is DirectoryLine.Item) return null
        if (source::class == target::class && parent(source) == parent(target)) {
            if (fraction < .32f) return "before"
            if (fraction > .68f) return "after"
        }
        if (target == parent(source)) return null
        var owner = parent(target)
        while (owner != null) {
            if (owner == source) return null
            owner = parent(owner)
        }
        return "inside"
    }

    /** Include collapsed branches, but never descend into the source itself. */
    fun destinations(source: DirectoryLine): List<DirectoryLine> {
        val owner = parent(source)
        return lines(emptySet(), emptySet(), source).filter {
            it != source && it != owner && (it is DirectoryLine.Folder ||
                source is DirectoryLine.Item && it is DirectoryLine.Item && records[it.index].id.isNotBlank())
        }
    }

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

    fun lines(books: Set<String>, documents: Set<String>, except: DirectoryLine? = null): List<DirectoryLine> {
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
            if (line == except) continue
            when (line) {
                is DirectoryLine.Folder -> if (except != null || line.path in books) appendBranch(line.path, line.depth + 1)
                is DirectoryLine.Item -> if (except != null || records[line.index].id in documents) {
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
