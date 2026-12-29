package app.suileaf

import android.app.AlertDialog
import android.graphics.Rect
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONObject

private enum class Shelf(val label: String) {
    ALL("全部笔记"), FAVOURITES("收藏"), LOCKED("已加锁"), TRASH("回收站")
}

private fun JSONObject.tags(): List<String> = optJSONArray("tags")?.let { list ->
    List(list.length()) { list.optString(it) }.filter(String::isNotBlank)
}.orEmpty()

/** No full bodies, private titles, or mutable bridge objects cross to the UI. */
private class DirectoryEntry(row: JSONObject) {
    val id = row.str("id")
    private val kind = row.str("kind")
    private val rev = row.str("rev")
    private val locked = row.optBoolean("locked")
    private val deleted = row.optBoolean("deleted")
    private val conflict = row.optBoolean("conflict")
    private val readable = !locked && !deleted && !conflict
    private val path = if (readable) row.str("path") else ""
    private val title = if (readable) row.str("title") else ""
    private val date = if (readable) row.str("date") else ""
    private val favorite = readable && row.optBoolean("favorite")
    private val icon = if (readable) noteIcon(row) else ""
    private val firstLine = if (!readable) "" else row.str("firstLine").ifBlank {
        row.str("body").lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }
            ?.trimStart('#')?.trim()?.take(72)
            ?.takeUnless { it.startsWith("![[table:") || it.contains("asset://") }.orEmpty()
    }
    val node = if (readable && kind == "note") {
        DirectoryRecord(path, id, row.str("parentId"), row.optInt("treeOrder", Int.MAX_VALUE))
    } else DirectoryRecord(path)

    fun target() = if (readable && kind == "note") TreeItem(kind, id, rev, path,
        directoryTitle(title, date, firstLine).ifBlank { "无标题笔记" }).takeIf { it.valid } else null

    fun metadata() = json("id" to id, "kind" to kind, "rev" to rev, "locked" to locked,
        "deleted" to deleted, "conflict" to conflict, "path" to path, "title" to title, "date" to date,
        "favorite" to favorite, "icon" to icon, "firstLine" to firstLine)
}

private class DirectorySnapshot(
    val items: List<DirectoryEntry>, val books: Map<String, NotebookEntry>, val tags: List<String>,
    val outline: DirectoryTree?, val token: String
) {
    fun target(line: DirectoryLine): TreeItem? = when (line) {
        is DirectoryLine.Item -> items[line.index].target()
        is DirectoryLine.Folder -> {
            val book = books[line.path] ?: NotebookEntry.implicit(line.path)
            TreeItem("notebook", book.id, book.rev, line.path, line.path)
        }
    }
}

private fun MainActivity.directorySnapshot(shelf: Shelf, tag: String): DirectorySnapshot {
    val sidebar = if (shelf != Shelf.TRASH) invokeCore(json("op" to "sidebar")) else null
    val notes = if (sidebar != null) sidebar.optJSONArray("notes").objects() else
        invokeCore(json("op" to "list", "deletedOnly" to true)).optJSONArray("items").objects()
            .filter { it.str("kind") in setOf("note", "notebook", "table") }
    // Older cores included the built-in table even before any row was created.
    val tables = sidebar?.optJSONArray("tables").objects().filterNot { it.str("id") == LEDGER }
    val visible = (notes + tables).filter {
        !it.optBoolean("locked") && !it.optBoolean("deleted") && !it.optBoolean("conflict")
    }
    val books = sidebar?.optJSONArray("notebooks").objects().mapNotNull(NotebookEntry::read).associateBy { it.path }
    val tags = visible.flatMap { it.tags() }.distinct().sorted()
    val records = when (shelf) {
        Shelf.LOCKED -> notes.filter { it.optBoolean("locked") && !it.optBoolean("deleted") }
        Shelf.TRASH -> notes.filter { it.optBoolean("deleted") }
        else -> visible.filter { item ->
            (shelf != Shelf.FAVOURITES || item.optBoolean("favorite")) &&
                (tag.isEmpty() || tag in item.tags())
        }
    }.map(::DirectoryEntry)
    val outline = if (shelf == Shelf.ALL && tag.isEmpty()) {
        val order = sidebar?.optJSONArray("bookOrder")
        val paths = if (order == null) emptyList() else List(order.length()) { order.optString(it) }
        DirectoryTree(books.keys.toList(), records.map { it.node }, paths)
    } else null
    return DirectorySnapshot(records, books, tags, outline, sidebar?.str("treeToken").orEmpty())
}

internal fun MainActivity.renderNotes() {
    var shelf = Shelf.ALL
    var tag = ""
    var path = ""
    var version = 0
    var offset = 0
    val selectedNote = directoryFocusId()
    var revealNote = selectedNote
    var revealBook: String? = null
    var outline: DirectoryTree? = null
    var movement: DirectoryMovement? = null
    var books: Map<String, NotebookEntry> = emptyMap()
    var records: List<DirectoryEntry> = emptyList()
    var allTags: List<String> = emptyList()
    val expanded = mutableSetOf<String>()
    val documents = mutableSetOf<String>()
    val creation = column()
    val naming = DirectoryNames(this, creation)
    val more = iconButton("more", "目录选项和设置") {}
    val pane = writingComponent("笔记目录") {
        add(iconButton("plus", "新建笔记", true) { if (naming.ready()) newNote(path) })
        gap(7)
        add(more)
    }
    val search = button("搜索笔记") {
        if (naming.ready()) openQuickFind(path)
    }.apply {
        setTextColor(Faded)
        textSize = 16f
        gravity = Gravity.CENTER_VERTICAL or Gravity.START
        setCompoundDrawablesRelative(lineIcon("search", 19, Faded), null, null, null)
        compoundDrawablePadding = dp(10)
        minimumHeight = dp(48)
    }
    onFind = { if (search.visibility == View.VISIBLE) search.performClick() }
    pane.add(search)
    pane.gap(10)
    val controls = row()
    val undo = column()
    val items = column()
    pane.add(controls)
    pane.add(undo)
    pane.add(creation)
    pane.gap(6)
    pane.add(items)

    lateinit var reload: () -> Unit
    lateinit var editBook: (View?, String, String, String) -> Unit
    fun chooseBookIcon(current: String) {
        if (!naming.ready()) return
        val start = version
        val book = books[current] ?: NotebookEntry.implicit(current)
        editNotebookIcon(book) {
            if (start == version && naming.ready()) {
                revealBook = current
                reload()
            }
        }
    }

    fun drawItems(toggled: Int = -1) {
        items.removeAllViews()
        val index = outline
        val actions = movement
        val tree = index != null
        val lines = index?.lines(expanded, documents) ?: records.indices.map { DirectoryLine.Item(it, 0) }
        val focus = if (tree && (revealNote != null || revealBook != null)) {
            lines.indexOfFirst { line ->
                when (line) {
                    is DirectoryLine.Folder -> line.path == revealBook
                    is DirectoryLine.Item -> records[line.index].id == revealNote
                }
            }
        } else -1
        if (tree) {
            revealNote = null
            revealBook = null
        }
        // Keep the active note visible without inflating thousands of views before it.
        if (focus >= 0) offset = (focus - 20).coerceAtLeast(0)
        if (offset >= lines.size) offset = (lines.size - 40).coerceAtLeast(0)
        if (offset > 0) items.add(button("显示前面的文档") {
            if (!naming.ready()) return@button
            offset = (offset - 40).coerceAtLeast(0)
            drawItems()
        })
        if (lines.isEmpty()) {
            val empty = when {
                tag.isNotEmpty() -> "没有匹配的笔记"
                shelf == Shelf.LOCKED -> "还没有独立加锁的笔记"
                shelf == Shelf.FAVOURITES -> "还没有收藏的笔记"
                shelf == Shelf.TRASH -> "回收站是空的"
                else -> "点右上角的加号，写下第一篇笔记"
            }
            items.gap(38)
            items.add(text(empty, 16, Faded).apply {
                gravity = Gravity.CENTER
                setCompoundDrawablesRelative(null, lineIcon("note", 32), null, null)
                compoundDrawablePadding = dp(14)
            })
        }
        if (shelf == Shelf.TRASH && lines.isNotEmpty()) {
            items.add(text("点选记录可恢复到删除前的版本。", 14, Faded))
        }
        for (position in offset until minOf(offset + 40, lines.size)) {
            val line = lines[position]
            val indent = dp(12 * minOf(line.depth, 5))
            when (line) {
                is DirectoryLine.Folder -> {
                    val current = line.path
                    val open = current in expanded
                    val name = current.substringAfterLast('/')
                    val folder = row().apply {
                        minimumHeight = dp(50)
                        setPadding(indent + dp(6), 0, dp(4), 0)
                        if (current == path) background = surface(Mist, 16)
                        val arrow = iconButton("right", if (open) "收起 $name" else "展开 $name") {}
                        arrow.apply {
                            background = null
                            turnDisclosure(open, position == toggled)
                            isClickable = false
                            isFocusable = false
                            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                        }
                        addView(arrow, dp(27), dp(42))
                        val book = books[current]
                        val icon = directoryIcon("folder", book?.icon.orEmpty(), name) { chooseBookIcon(current) }
                        addView(icon, dp(40), dp(44))
                        add(text(name, 16, Ink, true).apply {
                            maxLines = 1
                            ellipsize = TextUtils.TruncateAt.END
                        }, 1f)
                        add(iconButton("plus", "在 $current 新建笔记") { if (naming.ready()) newNote(current) }.apply {
                            background = listFeedback(24)
                        })
                        contentDescription = current + if (open) "，已展开" else "，已收起"
                        foreground = listFeedback(16)
                        fun menu() {
                            if (!naming.ready()) return
                            showDirectoryMenu(this, name, buildList {
                                add(DirectoryAction("note", "新建笔记") { newNote(current) })
                                add(DirectoryAction("folder", "新建子目录") { editBook(null, current, "", "") })
                                add(DirectoryAction("image", "更换图标") { chooseBookIcon(current) })
                                if (book != null) add(DirectoryAction("edit", "重命名") {
                                    editBook(this@apply, current.substringBeforeLast('/', ""), current, book.rev)
                                })
                                add(DirectoryAction("lock", "新建加密笔记") { newPrivateNote(current) })
                                actions?.let { addAll(it.menu(line)) }
                            })
                        }
                        directoryMenu(::menu)
                        icon.directoryMenu(::menu)
                        actions?.bind(this, icon, line)
                        setOnClickListener {
                            if (!naming.ready()) return@setOnClickListener
                            if (open) {
                                expanded.removeAll { withinPath(it, current) }
                                if (withinPath(path, current)) path = current.substringBeforeLast('/', "")
                            } else {
                                expanded.add(current)
                                path = current
                            }
                            drawItems(position)
                        }
                    }
                    items.add(folder)
                }
                is DirectoryLine.Item -> {
                    val item = records[line.index].metadata()
                    if (item.optBoolean("locked") || item.optBoolean("deleted") || item.optBoolean("conflict")) {
                        items.gap(6)
                        items.add(noteCard(item))
                    } else {
                        val id = item.str("id")
                        val start = version
                        fun reloadCurrent() {
                            if (version == start && naming.ready()) {
                                revealNote = id
                                reload()
                            }
                        }
                        fun changeIcon() = editDirectoryIcon(item, ::reloadCurrent)
                        val row = directoryEntry(item, naming, indent, tree, id == selectedNote,
                            index?.hasChildren(line.index) == true, id in documents, position == toggled, {
                                if (!documents.add(id)) documents.remove(id)
                                drawItems(position)
                            }, ::changeIcon) { target, icon -> actions?.bind(target, icon, line) }
                        if (item.str("kind") == "note") row.directoryMenu {
                            if (version != start || !naming.ready()) return@directoryMenu
                            val favorite = item.optBoolean("favorite")
                            val title = directoryTitle(item.str("title"), item.str("date"), item.str("firstLine"))
                            showDirectoryMenu(row, title.ifBlank { "无标题笔记" }, listOf(
                                DirectoryAction("note", "打开笔记") { openDirectoryNote(item) },
                                DirectoryAction("plus", "新建子文档") { newChild(item) },
                                DirectoryAction("edit", "重命名") {
                                    naming.edit(row, "笔记标题", item.str("title")) { next, fail, finish ->
                                        updateDirectoryNote(item, "title", next, fail) {
                                            finish()
                                            reloadCurrent()
                                        }
                                    }
                                },
                                DirectoryAction("image", "更换图标", ::changeIcon),
                                DirectoryAction("star", if (favorite) "移出收藏" else "加入收藏") {
                                    updateDirectoryNote(item, "favorite", !favorite, ::toast, ::reloadCurrent)
                                }
                            ) + (actions?.menu(line) ?: listOf(
                                DirectoryAction("trash", "移入回收站") {
                                    trashFromDirectory(item) { if (start == version && naming.ready()) reload() }
                                }
                            )))
                        }
                        items.add(row)
                    }
                }
            }
            if (position == focus) {
                val target = items.getChildAt(items.childCount - 1)
                target.enterMotion(writing = true)
                target.post {
                    if (target.isAttachedToWindow) {
                        target.requestRectangleOnScreen(Rect(0, 0, target.width, target.height))
                    }
                }
            }
        }
        if (lines.size > offset + 40) items.add(button("继续显示") {
            if (!naming.ready()) return@button
            offset += 40
            drawItems()
        })
    }

    reload = {
        val requestVersion = ++version
        val selected = shelf
        val readable = selected == Shelf.ALL || selected == Shelf.FAVOURITES
        search.visibility = if (readable) View.VISIBLE else View.GONE
        if (selected != Shelf.ALL || tag.isNotEmpty()) path = ""
        offset = 0
        outline = null
        movement = null
        undo.removeAllViews()
        controls.removeAllViews()
        items.removeAllViews()
        val filtered = selected != Shelf.ALL || tag.isNotEmpty()
        if (filtered) {
            controls.add(text(tag.ifEmpty { selected.label }, 15, Pine, true).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            }, 1f)
            controls.add(button("清除筛选") {
                if (!naming.ready()) return@button
                tag = ""
                shelf = Shelf.ALL
                reload()
            })
        }
        val waiting = text("读取目录…", 14, Faded)
        items.add(waiting)
        val selectedTag = tag
        val vault = vaultId
        worker({ directorySnapshot(selected, selectedTag) }, {
            if (version == requestVersion) {
                waiting.text = it
                waiting.setTextColor(Danger)
                items.add(button("重试") { reload() })
            }
        }) { data ->
            if (version != requestVersion || vaultId != vault) return@worker
            books = data.books
            if (selected != Shelf.TRASH) allTags = data.tags
            records = data.items
            outline = data.outline
            if (data.outline != null && data.token.isNotBlank()) {
                movement = DirectoryMovement(this, data.outline, data.token, naming, data::target,
                    { version == requestVersion }) { focus, next, batch ->
                    if (focus?.book == true && next != null) {
                        if (next != focus.path) {
                            val nested = expanded.filter { withinPath(it, focus.path) }
                            expanded.removeAll(nested.toSet())
                            nested.forEach { expanded.add(next + it.removePrefix(focus.path)) }
                            if (withinPath(path, focus.path)) path = next + path.removePrefix(focus.path)
                        }
                        expandPath(next.substringBeforeLast('/', ""), expanded)
                        revealBook = next
                    } else if (focus != null) {
                        revealNote = focus.id
                    } else if (next != null) {
                        expanded.removeAll { withinPath(it, next) }
                        if (withinPath(path, next)) path = next.substringBeforeLast('/', "")
                    }
                    reload()
                    if (batch != null) {
                        undo.add(button("已移入回收站 ${batch.length()} 项 · 撤销") { movement?.undo(batch) })
                        undo.post { undo.requestRectangleOnScreen(Rect(0, 0, undo.width, undo.height)) }
                    }
                }
            }
            revealNote?.let { id -> data.outline?.reveal(id, expanded, documents)?.let { path = it } }
            drawItems()
        }
    }

    fun filter(target: Shelf, selectedTag: String = "") {
        shelf = target
        tag = selectedTag
        reload()
    }

    editBook = { previous, parent, original, revision ->
        val rename = original.isNotEmpty()
        val start = version
        val message = when {
            rename -> "同时更新可访问文档的路径。加锁、已删除和冲突项保留原路径。"
            parent.isNotBlank() -> "在「$parent」中新建"
            else -> ""
        }
        naming.edit(previous, if (parent.isEmpty()) "笔记本名称" else "子目录名称",
            original.substringAfterLast('/'), message) { name, fail, finish ->
            val next = notebookPath(parent, name)
            if (next == null) {
                fail("请填写一个名称，不含斜杠或控制符。")
                return@edit
            }
            val command = if (rename) json("op" to "renameNotebook", "path" to original,
                "newPath" to next, "rev" to revision) else json("op" to "createNotebook", "path" to next)
            request(command, fail) { result ->
                savedLocally()
                finish()
                val actual = result.str("path")
                if (actual == next && start == version) {
                    if (rename) expanded.removeAll { withinPath(it, original) }
                    val skipped = result.optInt("skippedLocked") + result.optInt("skippedDeleted") +
                        result.optInt("skippedConflicts")
                    if (skipped > 0) toast("已更新 ${result.optInt("updated")} 项，全库跳过 $skipped 项。")
                    expandPath(actual, expanded)
                    path = actual
                    revealNote = null
                    revealBook = actual
                    filter(Shelf.ALL)
                } else toast("笔记本已保存，请重新打开目录查看。")
            }
        }
    }

    fun createBook(parent: String) = editBook(null, parent, "", "")

    val newBook = button("新建笔记本") { createBook("") }.apply {
        background = listFeedback(20)
        setCompoundDrawablesRelative(lineIcon("folder", 18), null, null, null)
        compoundDrawablePadding = dp(6)
    }
    pane.addView(newBook, pane.indexOfChild(creation), LinearLayout.LayoutParams(-2, -2))
    more.setOnClickListener {
        if (!naming.ready()) return@setOnClickListener
        val menu = mutableListOf<Pair<String, () -> Unit>>()
        if (path.isNotEmpty()) menu.add("新建子目录" to { createBook(path) })
        if (path.isNotEmpty()) menu.add("更换笔记本图标" to { chooseBookIcon(path) })
        books[path]?.let { book ->
            val previous = path
            menu.add("重命名笔记本" to { editBook(null, previous.substringBeforeLast('/', ""), previous, book.rev) })
        }
        menu.add("新建加密笔记" to { newPrivateNote(path) })
        menu.add("收藏" to { filter(Shelf.FAVOURITES) })
        menu.add("按标签查找" to {
            val options = allTags
            if (options.isEmpty()) toast("还没有可见的标签")
            else showDialog(AlertDialog.Builder(this).setTitle("选择标签")
                .setItems(options.toTypedArray()) { _, i -> filter(Shelf.ALL, options[i]) }
                .setNegativeButton("取消", null))
        })
        menu.add("已加锁" to { filter(Shelf.LOCKED) })
        menu.add("回收站" to { filter(Shelf.TRASH) })
        menu.add(setupLabel to { goSettings() })
        showDialog(AlertDialog.Builder(this).setTitle("目录选项")
            .setItems(menu.map { it.first }.toTypedArray()) { _, index -> menu[index].second() }
            .setNegativeButton("取消", null))
    }
    reload()
}

private fun MainActivity.directoryIcon(
    fallback: String, emoji: String, title: String, choose: () -> Unit
): View {
    val icon = if (emoji.isEmpty()) iconButton(fallback, "更换图标", action = choose)
    else text(emoji, 20).apply {
        gravity = Gravity.CENTER
        maxLines = 1
        setOnClickListener { choose() }
    }
    icon.background = listFeedback(20)
    icon.contentDescription = "更换「$title」的图标"
    return icon
}

private fun MainActivity.directoryEntry(
    item: JSONObject, naming: DirectoryNames, indent: Int, tree: Boolean, selected: Boolean, hasChildren: Boolean,
    expanded: Boolean, toggled: Boolean, toggle: () -> Unit, changeIcon: () -> Unit,
    bindMovement: (View, View) -> Unit
): LinearLayout {
    val table = item.str("kind") == "table"
    val date = item.str("date")
    val icon = when {
        table -> "table"
        date.isNotBlank() -> "calendar"
        else -> "note"
    }
    val emoji = safeNoteIcon(item.str("icon"))
    val title = directoryTitle(item.str("title"), date, item.str("firstLine"))
        .ifBlank { if (table) "未命名表格" else "无标题笔记" }
    return row().apply {
        setPadding(indent, 0, 0, 0)
        minimumHeight = dp(48)
        if (selected) background = surface(Mist, 16)
        foreground = listFeedback(16)
        if (hasChildren) {
            val label = if (expanded) "收起 $title" else "展开 $title"
            addView(iconButton("right", label) { if (naming.ready()) toggle() }.apply {
                background = listFeedback(18)
                turnDisclosure(expanded, toggled)
            }, dp(36), dp(36))
        } else if (tree) gap(36)
        val iconView = directoryIcon(icon, emoji, title) { if (naming.ready()) changeIcon() }
        if (table) {
            iconView.isClickable = false
            iconView.isFocusable = false
            iconView.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            iconView.background = null
        } else {
            iconView.directoryMenu { performLongClick() }
            bindMovement(this, iconView)
        }
        addView(iconView, dp(40), dp(44))
        add(column().apply {
            add(text(title, 16, if (selected) Pine else Ink, selected).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            })
            if (!tree) {
                val subtitle = listOf(item.str("path"), item.str("firstLine").takeUnless { it == title }.orEmpty())
                    .filter(String::isNotBlank).joinToString(" · ")
                if (subtitle.isNotEmpty()) add(text(subtitle, 13, Faded).apply {
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                })
            }
        }, 1f)
        if (item.optBoolean("favorite")) add(text("", 12).apply {
            setCompoundDrawablesRelative(lineIcon("star", 15), null, null, null)
            contentDescription = "收藏"
        })
        if (!table) add(iconButton("plus", "在「$title」下新建子文档") { if (naming.ready()) newChild(item) }.apply {
            background = listFeedback(24)
        })
        setOnClickListener {
            if (!naming.ready()) return@setOnClickListener
            if (table) deliverTable(item) { goTables(it) } else openDirectoryNote(item)
        }
    }
}

private fun MainActivity.newPrivateNote(path: String) {
    val fields = column(18)
    val first = field("单篇密码", secret = true)
    val second = field("再次输入单篇密码", secret = true)
    fields.add(text("忘记独立密码将无法访问此笔记。请单独保管。", 14, Danger))
    fields.gap()
    fields.add(first)
    fields.gap()
    fields.add(second)
    val dialog = showDialog(AlertDialog.Builder(this).setTitle("设置单篇密码")
        .setView(ScrollView(this).apply { addView(fields) })
        .setNegativeButton("取消", null).setPositiveButton("开始写作", null))
    dialog.getButton(-1).setOnClickListener {
        val pass = first.text.toString()
        if (pass.codePointCount(0, pass.length) < 8 || pass != second.text.toString()) {
            second.error = "请确认两次输入相同且不少于 8 个字符"
        } else {
            first.text.clear()
            second.text.clear()
            dialog.dismiss()
            goEditor(json("path" to path), pass, focusDraft = true)
        }
    }
}
