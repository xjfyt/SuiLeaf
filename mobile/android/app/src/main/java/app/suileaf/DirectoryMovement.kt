package app.suileaf

import android.app.AlertDialog
import android.content.ClipData
import android.graphics.drawable.LayerDrawable
import android.text.Editable
import android.text.TextWatcher
import android.view.DragEvent
import android.view.Gravity
import android.view.View
import android.widget.ArrayAdapter
import android.widget.LinearLayout
import android.widget.ListView
import org.json.JSONArray
import org.json.JSONObject

/** One controller per sidebar response. Drag handles only exchange an in-process reference. */
internal class DirectoryMovement(
    private val host: MainActivity,
    private val tree: DirectoryTree,
    private val token: String,
    private val naming: DirectoryNames,
    private val resolve: (DirectoryLine) -> TreeItem?,
    private val current: () -> Boolean,
    private val refresh: (focus: TreeItem?, path: String?, undo: JSONArray?) -> Unit
) {
    private val vault = host.vaultId
    private val active = host.activeCheck()
    private fun live() = active() && current() && host.authForeground && vault.isNotBlank() && host.vaultId == vault
    private fun ready() = live() && naming.ready()

    private fun submit(command: JSONObject, success: (JSONObject) -> Unit) {
        if (!ready()) return
        naming.arranging = true
        host.worker({
            if (!active() || host.vaultId != vault || !host.authForeground) throw CoreFailure("请重新打开目录。")
            host.invokeCore(command)
        }, { message ->
            naming.arranging = false
            if (live()) {
                host.toast(message)
                refresh(null, null, null)
            }
        }) { result ->
            naming.arranging = false
            if (live()) success(result)
        }
    }

    private fun move(source: TreeItem, position: String, target: TreeItem? = null) {
        submit(source.move(vault, token, position, target)) { result ->
            host.savedLocally()
            result.directorySkips().takeIf { it.isNotEmpty() }?.let(host::toast)
            refresh(source, source.movedPath(position, target), null)
        }
    }

    private fun trash(source: TreeItem) {
        submit(source.trash(vault)) { result ->
            val plan = TrashPreview.read(source, result)
                ?: return@submit host.toast("未能核对回收范围，请刷新目录。")
            host.showDialog(AlertDialog.Builder(host).setTitle("移入回收站？").setMessage(plan.message)
                .setNegativeButton("取消", null).setPositiveButton("移入") { _, _ ->
                    submit(source.trash(vault, plan.token)) { report ->
                        host.savedLocally()
                        val undo = plan.undo(report)
                        if (undo == null) host.toast("请前往回收站核对结果。")
                        else plan.ids.forEach(host::forgetDirectoryNote)
                        refresh(null, source.path.takeIf { source.book }, undo)
                    }
                })
        }
    }

    fun undo(items: JSONArray) {
        submit(json("op" to "undoTrash", "vaultId" to vault, "items" to items)) {
            host.savedLocally()
            host.toast("已撤销移入回收站")
            refresh(null, null, null)
        }
    }

    fun menu(line: DirectoryLine): List<DirectoryAction> = buildList {
        val source = resolve(line) ?: return@buildList
        if (source.explicit) {
            tree.neighbor(line, -1)?.let(resolve)?.let { above ->
                add(DirectoryAction("up", "上移") { move(source, "before", above) })
            }
            tree.neighbor(line, 1)?.let(resolve)?.let { below ->
                add(DirectoryAction("down", "下移") { move(source, "after", below) })
            }
            add(DirectoryAction("folder", "移动到…") { choose(line, source) })
            if (size > 1) add(DirectoryAction("undo", "恢复同级默认排序") { move(source, "reset") })
        }
        add(DirectoryAction("trash", "移入回收站") { trash(source) })
    }

    private fun choose(line: DirectoryLine, source: TreeItem) = with(host) {
        if (!ready()) return@with
        val notes = mutableMapOf<Int, TreeItem?>()
        fun lookup(line: DirectoryLine) = if (line is DirectoryLine.Item)
            notes.getOrPut(line.index) { resolve(line) } else resolve(line)
        val choices = buildList<Pair<String, TreeItem?>> {
            if (line.depth > 0) add("根目录" to null)
            for (target in tree.destinations(line)) {
                val item = lookup(target) ?: continue
                val label = when (target) {
                    is DirectoryLine.Folder -> "笔记本 · ${item.path}"
                    is DirectoryLine.Item -> (listOf(item.path) +
                        tree.noteTrail(target).mapNotNull { lookup(it)?.label?.take(80) })
                        .filter { it.isNotBlank() }.joinToString("  ›  ")
                }
                add(label to item)
            }
        }
        if (choices.isEmpty()) return@with toast("还没有其他可移动到的位置")
        val search = field(if (source.book) "查找笔记本" else "查找笔记本或笔记")
        val results = ListView(this).apply {
            divider = null
            selector = listFeedback(14)
            isSaveEnabled = false
        }
        val panel = column(12).apply {
            add(search)
            gap(8)
            val empty = text("没有匹配的位置", 14, Faded).apply { gravity = Gravity.CENTER }
            add(empty)
            results.emptyView = empty
            addView(results, LinearLayout.LayoutParams(-1, dp(330), 1f))
        }
        var shown = choices
        fun filter(query: String) {
            shown = choices.filter { it.first.contains(query, ignoreCase = true) }
            results.adapter = ArrayAdapter(this, android.R.layout.simple_list_item_1, shown.map { it.first })
        }
        filter("")
        search.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) = filter(s.toString().trim())
        })
        val dialog = showDialog(AlertDialog.Builder(this).setTitle("移动到").setView(panel)
            .setNegativeButton("取消", null))
        results.setOnItemClickListener { _, _, index, _ ->
            if (ready() && dialog.isShowing && panel.hasWindowFocus() && index in shown.indices) {
                dialog.dismiss()
                move(source, "inside", shown[index].second)
            }
        }
    }

    private class Drag(val owner: DirectoryMovement, val line: DirectoryLine)

    /** Row long press still opens the menu. Long press the icon to drag, tap it to change the icon. */
    fun bind(row: View, icon: View, line: DirectoryLine) = with(host) {
        val target = resolve(line) ?: return@with
        if (target.explicit) {
            icon.contentDescription = "${icon.contentDescription}，长按拖动"
            icon.setOnLongClickListener {
                if (!ready() || !row.hasWindowFocus()) return@setOnLongClickListener false
                icon.startDragAndDrop(ClipData.newPlainText("", ""), View.DragShadowBuilder(icon), Drag(this@DirectoryMovement, line), 0)
            }
        }
        val original = row.background
        var shown: String? = null
        fun indicate(position: String?) {
            if (shown == position) return
            shown = position
            row.background = when (position) {
                null -> original
                "inside" -> surface(Mist, 16, Pine)
                else -> LayerDrawable(arrayOf(surface(Pine, 2))).apply {
                    setLayerGravity(0, Gravity.FILL_HORIZONTAL or
                        (if (position == "before") Gravity.TOP else Gravity.BOTTOM))
                    setLayerHeight(0, dp(3))
                    setLayerInset(0, row.paddingLeft, 0, dp(8), 0)
                }
            }
        }
        row.setOnDragListener { _, event ->
            val drag = event.localState as? Drag
            if (drag?.owner !== this@DirectoryMovement || drag.line == line) return@setOnDragListener false
            when (event.action) {
                DragEvent.ACTION_DRAG_STARTED -> live()
                DragEvent.ACTION_DRAG_LOCATION -> {
                    indicate(tree.drop(drag.line, line, event.y / row.height))
                    true
                }
                DragEvent.ACTION_DROP -> {
                    indicate(null)
                    val position = tree.drop(drag.line, line, event.y / row.height)
                    val source = resolve(drag.line)
                    if (position == null || source == null || !ready() || !row.hasWindowFocus()) false
                    else {
                        move(source, position, target)
                        true
                    }
                }
                DragEvent.ACTION_DRAG_EXITED, DragEvent.ACTION_DRAG_ENDED -> {
                    indicate(null)
                    true
                }
                else -> true
            }
        }
    }
}
