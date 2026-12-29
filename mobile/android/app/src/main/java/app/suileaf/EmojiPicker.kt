package app.suileaf

import android.app.AlertDialog
import android.text.Editable
import android.text.InputFilter
import android.text.TextUtils
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.InputMethodManager
import android.widget.AbsListView
import android.widget.BaseAdapter
import android.widget.FrameLayout
import android.widget.GridView
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView

/** 核对会话后至多交付一次。记录本身的修订和访问范围由发起页在保存前核对。 */
internal class IconSelection(private val vault: String) {
    private var closed = false

    fun cancel() { closed = true }

    fun select(
        currentVault: String, active: Boolean, glyph: String, deliver: (String) -> Unit
    ) {
        if (closed) return
        closed = true
        if (active && vault.isNotBlank() && vault == currentVault) deliver(glyph)
    }
}

private class EmojiCells(
    val host: MainActivity, val current: String
) : BaseAdapter() {
    var entries: List<EmojiEntry> = emptyList()
        set(value) {
            field = value
            notifyDataSetChanged()
        }

    override fun getCount() = entries.size
    override fun getItem(position: Int) = entries[position]
    override fun getItemId(position: Int) = position.toLong()

    override fun getView(position: Int, recycle: View?, parent: ViewGroup): View {
        val item = entries[position]
        val cell = recycle as? TextView ?: host.text("", 25).apply {
            layoutParams = AbsListView.LayoutParams(-1, -2)
            minHeight = host.dp(50)
            gravity = Gravity.CENTER
            maxLines = 1
        }
        cell.tag = item
        cell.text = item.glyph
        cell.isActivated = item.glyph == current
        cell.background = if (cell.isActivated) host.surface(Mist, 16, Pine) else null
        cell.contentDescription = item.glyph + " " + item.keywords.substringBefore(' ') +
            if (cell.isActivated) "，当前图标" else ""
        return cell
    }
}

/** 常用是内置分类。不会保存搜索内容或从私人笔记统计使用频率。 */
internal fun MainActivity.pickNoteIcon(current: String, onSelect: (String) -> Unit) {
    if (vaultId.isBlank() || isFinishing || isDestroyed) return
    val active = activeCheck()
    val selection = IconSelection(vaultId)
    val panel = column(14).apply {
        isSaveEnabled = false
        background = glass(26)
    }
    val reset = button("恢复默认") {}.apply { background = listFeedback(22) }
    val close = iconButton("close", "关闭图标选择器") {}
    panel.add(row().apply {
        add(text("图标", 19, Ink, true).apply {
            isAccessibilityHeading = true
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }, 1f)
        add(reset)
        gap(4)
        add(close)
    })
    panel.gap(8)
    val input = field("搜索表情或关键词").apply {
        filters = arrayOf(InputFilter.LengthFilter(64))
        setCompoundDrawablesRelative(lineIcon("search", 18, Faded), null, null, null)
        compoundDrawablePadding = dp(8)
    }
    val clear = iconButton("close", "清除搜索") { input.text.clear() }.apply { visibility = View.GONE }
    panel.add(row().apply {
        add(input, 1f)
        add(clear)
    })
    panel.gap(8)
    val tabs = row()
    val highlight = View(this).apply {
        background = surface(Mist, 22)
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        visibility = View.INVISIBLE
    }
    val track = FrameLayout(this).apply {
        background = glass(24)
        // Absolute left matches target.left, including with an RTL system layout.
        addView(highlight, FrameLayout.LayoutParams(0, 0, Gravity.LEFT or Gravity.CENTER_VERTICAL))
        addView(tabs, FrameLayout.LayoutParams(-2, -2))
    }
    val scroll = HorizontalScrollView(this).apply {
        isHorizontalScrollBarEnabled = false
        addView(track)
    }
    panel.add(scroll)
    val cells = EmojiCells(this, current)
    val grid = GridView(this).apply {
        columnWidth = dp(49)
        numColumns = GridView.AUTO_FIT
        stretchMode = GridView.STRETCH_COLUMN_WIDTH
        selector = listFeedback(18)
        isSaveEnabled = false
        adapter = cells
    }
    val message = text("读取图标…", 15, Faded).apply {
        gravity = Gravity.CENTER
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    panel.addView(FrameLayout(this).apply {
        addView(grid)
        addView(message)
        grid.emptyView = message
    }, LinearLayout.LayoutParams(-1, dp(260), 1f))

    val dialog = showDialog(AlertDialog.Builder(this).setView(panel))
    // 失去前台焦点时不在遮罩层上保留图标和查询。复用宿主的安全窗口和会话清理。
    panel.viewTreeObserver.addOnWindowFocusChangeListener { focused ->
        if (!focused) {
            selection.cancel()
            dialog.dismiss()
        }
    }
    fun choose(glyph: String) {
        selection.select(vaultId, active() && dialog.isShowing && panel.hasWindowFocus(), glyph) {
            dialog.dismiss()
            onSelect(it)
        }
    }
    close.setOnClickListener { dialog.dismiss() }
    reset.setOnClickListener { choose("") }
    grid.setOnItemClickListener { _, view, index, _ ->
        // 搜索结果刷新后，旧点击不可落到相同位置的新图标。
        val item = cells.entries.getOrNull(index) ?: return@setOnItemClickListener
        if (view.tag == item) choose(item.glyph)
    }
    input.setOnEditorActionListener { _, _, _ ->
        getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(input.windowToken, 0)
        true
    }

    worker({
        assets.open("emoji.tsv").bufferedReader(Charsets.UTF_8).useLines { EmojiCatalog.read(it) }
    }, {
        if (dialog.isShowing) message.text = "暂时无法读取图标"
    }) { data ->
        if (!dialog.isShowing) return@worker
        var selected = data.categories.firstOrNull() ?: run {
            message.text = "暂无可用图标"
            return@worker
        }
        message.text = "没有匹配的图标"
        fun positionSelection(glide: Boolean) {
            val target = tabs.getChildAt(data.categories.indexOf(selected)) ?: return
            highlight.placeHighlight(target, tabs, glide)
        }
        fun refresh(changeCategory: Boolean = false) {
            val query = input.text.toString().trim()
            clear.visibility = if (input.text.isEmpty()) View.GONE else View.VISIBLE
            scroll.visibility = if (query.isEmpty()) View.VISIBLE else View.GONE
            for (index in data.categories.indices) {
                val control = tabs.getChildAt(index) as TextView
                val chosen = data.categories[index] == selected
                control.isSelected = chosen
                control.setTextColor(if (chosen) Pine else Faded)
            }
            if (changeCategory) {
                positionSelection(true)
                grid.enterMotion(writing = true)
            }
            cells.entries = data.search(selected, query)
            grid.setSelection(0)
        }
        for (category in data.categories) {
            tabs.add(button(category) {
                if (category != selected) {
                    selected = category
                    refresh(changeCategory = true)
                }
            }.apply {
                elevation = 0f
                background = listFeedback(22)
            })
        }
        tabs.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> positionSelection(false) }
        input.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) = refresh()
        })
        refresh()
    }
}
