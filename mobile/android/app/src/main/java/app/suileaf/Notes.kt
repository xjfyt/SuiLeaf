package app.suileaf

import android.app.AlertDialog
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONArray
import org.json.JSONObject

private enum class Shelf(val label: String) {
    ALL("全部笔记"), FAVOURITES("收藏"), LOCKED("已加锁"), TRASH("回收站")
}

private fun JSONObject.tags(): List<String> = optJSONArray("tags")?.let { list ->
    List(list.length()) { list.optString(it) }.filter(String::isNotBlank)
}.orEmpty()

/** Ordinary browsing only reads compact sidebar metadata. Full text stays off the UI thread. */
private fun MainActivity.directorySnapshot(query: String, shelf: Shelf): JSONObject {
    if (shelf == Shelf.TRASH) {
        val deleted = invokeCore(json("op" to "list", "kind" to "note", "deletedOnly" to true))
        return json("notes" to deleted.optJSONArray("items"))
    }
    if (query.isBlank()) return invokeCore(json("op" to "sidebar"))
    val hits = invokeCore(json("op" to "search", "query" to query)).optJSONArray("items").objects()
    val notes = JSONArray()
    for (hit in hits) {
        val row = json()
        for (key in listOf("id", "kind", "rev", "title", "path", "date", "tags", "favorite", "locked", "conflict", "deleted")) {
            if (!hit.isNull(key)) row.put(key, hit.opt(key))
        }
        val firstLine = hit.str("body").lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }
            ?.trimStart('#')?.trim()?.take(72)
        if (firstLine != null && !firstLine.startsWith("![[table:") && !firstLine.contains("asset://")) {
            row.put("firstLine", firstLine)
        }
        notes.put(row)
    }
    val tables = invokeCore(json("op" to "tables")).optJSONArray("items")
    return json("notes" to notes, "tables" to tables)
}

internal fun MainActivity.renderNotes() {
    var shelf = Shelf.ALL
    var tag = ""
    var path = ""
    var version = 0
    var limit = 40
    var books: Map<String, String> = emptyMap()
    var records: List<JSONObject> = emptyList()
    var allTags: List<String> = emptyList()
    var keyword = ""
    val expanded = mutableSetOf<String>()
    val more = iconButton("more", "目录选项和设置") {}
    val pane = writingComponent("笔记目录") {
        add(iconButton("plus", "新建笔记", true) { newNote(path) })
        gap(7)
        add(more)
    }
    val query = field("搜索笔记、标签和表格").apply {
        imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        background = null
    }
    val search = iconButton("search", "搜索") {}
    pane.add(journalToolbar(row()).apply {
        add(query, 1f)
        add(search)
    })
    pane.gap(10)
    val controls = row()
    val creation = column()
    val items = column()
    pane.add(controls)
    pane.add(creation)
    pane.gap(6)
    pane.add(items)

    lateinit var reloadAfterRename: (String, String) -> Unit
    fun drawItems() {
        items.removeAllViews()
        val tree = shelf == Shelf.ALL && tag.isEmpty() && keyword.isEmpty()
        val lines = if (tree) directoryLines(books.keys.toList(), records.map { it.str("path") }, expanded)
            else records.indices.map { DirectoryLine.Item(it, 0) }
        if (lines.isEmpty()) {
            val empty = when {
                keyword.isNotEmpty() || tag.isNotEmpty() -> "没有匹配的笔记"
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
        for (line in lines.take(limit)) {
            val indent = dp(14 * minOf(line.depth, 5))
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
                            rotation = if (open) 90f else 0f
                            isClickable = false
                            isFocusable = false
                            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                        }
                        addView(arrow, dp(27), dp(42))
                        add(text(name, 16, Ink, true).apply {
                            maxLines = 1
                            ellipsize = TextUtils.TruncateAt.END
                            setCompoundDrawablesRelative(lineIcon("folder", 20), null, null, null)
                            compoundDrawablePadding = dp(9)
                        }, 1f)
                        add(iconButton("plus", "在 $current 新建笔记") { newNote(current) }.apply {
                            background = listFeedback(24)
                        })
                        contentDescription = current + if (open) "，已展开" else "，已收起"
                        foreground = listFeedback(16)
                        books[current]?.let { revision ->
                            setOnLongClickListener {
                                renameBook(current, revision, reloadAfterRename)
                                true
                            }
                        }
                        setOnClickListener {
                            if (open) {
                                expanded.removeAll { withinPath(it, current) }
                                if (withinPath(path, current)) path = current.substringBeforeLast('/', "")
                            } else {
                                expanded.add(current)
                                path = current
                            }
                            drawItems()
                        }
                    }
                    items.add(folder)
                }
                is DirectoryLine.Item -> {
                    val item = records[line.index]
                    if (item.optBoolean("locked") || item.optBoolean("deleted") || item.optBoolean("conflict")) {
                        items.gap(6)
                        items.add(noteCard(item))
                    } else items.add(directoryEntry(item, indent, tree))
                }
            }
        }
        if (lines.size > limit) items.add(button("继续显示") { limit += 40; drawItems() })
    }

    fun reload() {
        val requestVersion = ++version
        val selected = shelf
        keyword = query.text.toString().trim()
        val term = keyword
        val readable = selected == Shelf.ALL || selected == Shelf.FAVOURITES
        query.isEnabled = readable
        query.hint = if (readable) "搜索笔记、标签和表格" else "此处内容不参与搜索"
        search.isEnabled = readable
        if (selected != Shelf.ALL || term.isNotEmpty() || tag.isNotEmpty()) path = ""
        limit = 40
        controls.removeAllViews()
        items.removeAllViews()
        val filtered = selected != Shelf.ALL || term.isNotEmpty() || tag.isNotEmpty()
        if (filtered) {
            controls.add(text(tag.ifEmpty { if (term.isEmpty()) selected.label else "筛选结果" }, 15, Pine, true).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            }, 1f)
            controls.add(button("清除筛选") {
                query.text.clear()
                tag = ""
                shelf = Shelf.ALL
                reload()
            })
        }
        val waiting = text("读取目录…", 14, Faded)
        items.add(waiting)
        worker({ directorySnapshot(term, selected) }, {
            if (version == requestVersion) {
                waiting.text = it
                waiting.setTextColor(Danger)
                items.add(button("重试") { reload() })
            }
        }) { data ->
            if (version != requestVersion) return@worker
            val notes = data.optJSONArray("notes").objects()
            val tables = data.optJSONArray("tables").objects()
            val visible = (notes + tables).filter {
                !it.optBoolean("locked") && !it.optBoolean("deleted") && !it.optBoolean("conflict")
            }
            if (term.isEmpty() && selected != Shelf.TRASH) {
                books = data.optJSONArray("notebooks").objects().associate { it.str("path") to it.str("rev") }
                allTags = visible.flatMap { it.tags() }.distinct().sorted()
            }
            records = when (selected) {
                Shelf.LOCKED -> notes.filter { it.optBoolean("locked") && !it.optBoolean("deleted") }
                Shelf.TRASH -> notes.filter { it.optBoolean("deleted") }
                else -> visible.filter { item ->
                    (selected != Shelf.FAVOURITES || item.optBoolean("favorite")) &&
                        (tag.isEmpty() || tag in item.tags()) &&
                        (item.str("kind") != "table" || tableMatches(term, item.str("id"),
                            item.str("title"), item.str("path"), item.tags()))
                }
            }
            drawItems()
        }
    }

    fun filter(target: Shelf, selectedTag: String = "") {
        shelf = target
        tag = selectedTag
        query.text.clear()
        reload()
    }

    reloadAfterRename = { before, after ->
        expanded.removeAll { withinPath(it, before) }
        path = after
        expanded.add(after)
        filter(Shelf.ALL)
    }

    fun createBook(parent: String) {
        if (creation.childCount != 0) return
        val name = field(if (parent.isEmpty()) "笔记本名称" else "子目录名称")
        val cancel = iconButton("close", "取消新建") { creation.removeAllViews() }
        val save = iconButton("check", "保存笔记本", true) {}
        val form = row().apply {
            add(name, 1f)
            gap(6)
            add(cancel)
            gap(6)
            add(save)
        }
        if (parent.isNotEmpty()) creation.add(text("在「$parent」中新建", 14, Faded))
        creation.add(form)
        fun busy(state: Boolean) {
            name.isEnabled = !state
            cancel.isEnabled = !state
            save.isEnabled = !state
        }
        save.setOnClickListener {
            val value = notebookPath(parent, name.text.toString())
            if (value == null) {
                name.error = "请填写一个名称，不含斜杠或控制符。"
                return@setOnClickListener
            }
            val start = version
            busy(true)
            request(json("op" to "createNotebook", "path" to value), {
                busy(false)
                name.error = it
            }) { created ->
                savedLocally()
                creation.removeAllViews()
                val actual = created.str("path")
                if (actual == value && version == start) {
                    expanded.add(actual)
                    path = actual
                    filter(Shelf.ALL)
                } else toast("笔记本已保存，请重新打开目录查看。")
            }
        }
        name.setOnEditorActionListener { _, action, _ ->
            if (action == EditorInfo.IME_ACTION_DONE && save.isEnabled) save.performClick() else false
        }
        name.requestFocus()
        name.post {
            if (name.isAttachedToWindow && name.hasFocus()) {
                getSystemService(InputMethodManager::class.java)?.showSoftInput(name, InputMethodManager.SHOW_IMPLICIT)
            }
        }
    }

    val newBook = button("新建笔记本") { createBook("") }.apply {
        background = listFeedback(20)
        setCompoundDrawablesRelative(lineIcon("folder", 18), null, null, null)
        compoundDrawablePadding = dp(6)
    }
    pane.addView(newBook, pane.indexOfChild(creation), LinearLayout.LayoutParams(-2, -2))
    more.setOnClickListener {
        val menu = mutableListOf<Pair<String, () -> Unit>>()
        if (path.isNotEmpty()) menu.add("新建子目录" to { createBook(path) })
        books[path]?.let { revision ->
            val previous = path
            menu.add("重命名笔记本" to { renameBook(previous, revision, reloadAfterRename) })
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
    search.setOnClickListener { reload() }
    query.setOnEditorActionListener { _, action, _ ->
        if (action == EditorInfo.IME_ACTION_SEARCH) { reload(); true } else false
    }
    reload()
}

private fun MainActivity.directoryEntry(item: JSONObject, indent: Int, tree: Boolean): LinearLayout {
    val table = item.str("kind") == "table"
    val id = item.str("id")
    val icon = when {
        table -> "table"
        item.str("date").isNotBlank() -> "calendar"
        else -> "note"
    }
    val title = item.str("title").takeUnless { it == item.str("date") }.orEmpty()
        .ifBlank { item.str("firstLine") }.ifBlank { item.str("date") }
        .ifBlank { if (id == "ledger") "收支流水" else if (table) "未命名表格" else "无标题笔记" }
    return row().apply {
        setPadding(indent + dp(if (tree) 33 else 10), dp(6), dp(8), dp(6))
        minimumHeight = dp(48)
        foreground = listFeedback(16)
        add(column().apply {
            add(text(title, 16, Ink).apply {
                setCompoundDrawablesRelative(lineIcon(icon, 19), null, null, null)
                compoundDrawablePadding = dp(9)
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            })
            if (!tree && item.str("path").isNotBlank()) add(text(item.str("path"), 13, Faded).apply {
                setPadding(dp(28), 0, 0, 0)
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            })
        }, 1f)
        if (item.optBoolean("favorite")) add(text("收藏", 12, Faded))
        setOnClickListener { if (table) goTables(id) else openNote(id, false) }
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
            goEditor(json("path" to path), pass)
        }
    }
}

private fun MainActivity.renameBook(path: String, revision: String, done: (String, String) -> Unit) {
    val form = column(18)
    val name = field("笔记本名称", path.substringAfterLast('/'))
    form.add(name)
    form.gap()
    form.add(text("同步修改可访问的子目录、笔记和表格的路径。加锁、已删除和冲突记录保留原路径。", 14, Faded))
    val dialog = showDialog(AlertDialog.Builder(this).setTitle("重命名笔记本")
        .setView(ScrollView(this).apply { addView(form) })
        .setNegativeButton("取消", null).setPositiveButton("重命名", null))
    val save = dialog.getButton(-1)
    fun busy(value: Boolean) {
        dialog.setCancelable(!value)
        name.isEnabled = !value
        dialog.getButton(-2).isEnabled = !value
        save.isEnabled = !value
    }
    save.setOnClickListener {
        val next = notebookPath(path.substringBeforeLast('/', ""), name.text.toString())
        if (next == null || next == path) {
            name.error = "请输入有效的新名称"
            return@setOnClickListener
        }
        busy(true)
        request(json("op" to "renameNotebook", "path" to path, "newPath" to next, "rev" to revision),
            { busy(false); name.error = it }) { result ->
            dialog.dismiss()
            savedLocally()
            val skipped = result.optInt("skippedLocked") + result.optInt("skippedDeleted") + result.optInt("skippedConflicts")
            if (skipped > 0) toast("已更新 ${result.optInt("updated")} 项，全库跳过 $skipped 项。")
            done(path, result.str("path", next))
        }
    }
}
