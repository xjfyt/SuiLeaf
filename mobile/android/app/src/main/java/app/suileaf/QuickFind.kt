package app.suileaf

import android.app.AlertDialog
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.text.Editable
import android.text.InputFilter
import android.text.TextUtils
import android.text.TextWatcher
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.BaseAdapter
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ListView

private class FindRows(private val host: MainActivity, val session: FindSession) : BaseAdapter() {
    private inner class Holder {
        var bound: FindRow? = null
        val symbol = host.text("", 20).apply { gravity = Gravity.CENTER; maxLines = 1 }
        val title = host.text("", 16).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }
        val detail = host.text("", 13, Faded).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }
        val row = host.row().apply {
            minimumHeight = host.dp(48)
            setPadding(host.dp(6), host.dp(7), host.dp(12), host.dp(7))
            addView(symbol, host.dp(36), host.dp(32))
            gap(6)
            add(host.column().apply { add(title); add(detail) }, 1f)
            tag = this@Holder
        }

        fun bind(item: FindRow, selected: Boolean) {
            val hit = (item as? FindRow.Result)?.target
            title.text = when (item) {
                FindRow.NewNote -> "新建笔记"
                FindRow.Today -> "今天的日记"
                is FindRow.Result -> item.target.title
                is FindRow.Heading -> error("标题应使用专门的行")
            }
            detail.text = hit?.details
            detail.visibility = if (detail.text.isNotEmpty()) View.VISIBLE else View.GONE
            symbol.text = hit?.glyph
            val icon = hit?.symbol ?: if (item == FindRow.Today) "today" else "edit"
            val image = if (hit?.glyph.isNullOrEmpty()) host.lineIcon(icon, 20, if (selected) Pine else Faded) else null
            symbol.setCompoundDrawablesRelative(image, null, null, null)
            symbol.setPaddingRelative(if (image == null) 0 else host.dp(8), 0, 0, 0)
            title.setTextColor(if (selected) Pine else Ink)
            row.background = if (selected) host.surface(Mist, 15) else null
            row.isSelected = selected
            bound = item
        }
    }

    fun bound(view: View) = (view.tag as? Holder)?.bound

    override fun getItem(position: Int) = session.rows[position]
    override fun getCount() = session.rows.size
    override fun getItemId(position: Int) = position.toLong()
    override fun areAllItemsEnabled() = false
    override fun isEnabled(position: Int) = getItem(position) !is FindRow.Heading
    override fun getViewTypeCount() = 2
    override fun getItemViewType(position: Int) = if (isEnabled(position)) 1 else 0

    override fun getView(position: Int, recycle: View?, parent: ViewGroup): View {
        val entry = getItem(position)
        if (entry is FindRow.Heading) return host.text(entry.title, 13, Faded, true).apply {
            isAccessibilityHeading = true
            setPadding(host.dp(14), host.dp(13), 0, host.dp(6))
        }
        val holder = recycle?.tag as? Holder ?: Holder()
        holder.bind(entry, position == session.selected)
        return holder.row
    }
}

internal fun MainActivity.openQuickFind(path: String) {
    val vault = vaultId
    if (!authForeground || vault.isBlank()) return
    val active = activeCheck()
    val session = FindSession(vault)
    val state = FindRows(this, session)
    var scope = FindScope.ALL
    val input = field("搜索笔记").apply {
        background = null
        filters = arrayOf(InputFilter.LengthFilter(256))
        imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        setCompoundDrawablesRelative(lineIcon("search", 20, Faded), null, null, null)
        compoundDrawablePadding = dp(11)
        textSize = 18f
    }
    val clear = iconButton("close", "关闭搜索") {}.apply { background = listFeedback(22) }
    val list = ListView(this).apply {
        divider = null
        isSaveEnabled = false
        selector = listFeedback(15)
        adapter = state
    }
    val status = text("", 14, Faded).apply {
        gravity = Gravity.CENTER
        setPadding(dp(8), dp(10), dp(8), 0)
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    val tabs = row()
    val panel = column(9).apply {
        background = glass(27)
        clipToOutline = true
        add(row().apply { add(input, 1f); add(clear) })
        addView(View(this@openQuickFind).apply { setBackgroundColor(Border) }, -1, 1)
        add(status)
        addView(list, LinearLayout.LayoutParams(-1, dp(330), 1f))
        addView(View(this@openQuickFind).apply { setBackgroundColor(Border) }, -1, 1)
        gap(6)
        add(HorizontalScrollView(this@openQuickFind).apply {
            isHorizontalScrollBarEnabled = false
            addView(tabs)
        })
    }
    val dialog = showDialog(AlertDialog.Builder(this).setView(panel))
    dialog.window?.apply {
        setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        setLayout(minOf(dp(600), (resources.displayMetrics.widthPixels * .95f).toInt()), -2)
        setDimAmount(.27f)
        @Suppress("DEPRECATION")
        setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
    }
    dialog.setCanceledOnTouchOutside(true)
    fun valid() = active() && authForeground && vaultId == vault && dialog.isShowing
    fun choose(row: FindRow?) {
        if (!valid() || !panel.hasWindowFocus() || row == null || row is FindRow.Heading) return
        dialog.dismiss()
        when (row) {
            FindRow.NewNote -> newNote(path)
            FindRow.Today -> goDay()
            is FindRow.Result -> {
                val hit = row.target
                if (hit.table) deliverTable(hit.tableRef()) { goTables(it) }
                else request(json("op" to "get", "id" to hit.id)) { note ->
                    if (vault == vaultId && hit.matches(note)) goEditor(note)
                    else toast("笔记已变更，请重新搜索。")
                }
            }
            else -> Unit
        }
    }

    var pending: Runnable? = null
    var activateOnArrival: FindQuery? = null
    var waitingFor: FindQuery? = null
    val loading = Runnable {
        if (valid() && waitingFor != null && state.count == 0) {
            status.text = "正在搜索…"
            status.setTextColor(Faded)
            status.visibility = View.VISIBLE
        }
    }
    fun refresh() {
        input.removeCallbacks(loading)
        pending?.let(input::removeCallbacks)
        val query = session.start(input.text.toString(), scope)
        activateOnArrival = null
        waitingFor = query
        state.notifyDataSetChanged()
        list.setSelection(0)
        status.visibility = View.GONE
        clear.contentDescription = if (input.text.isEmpty()) "关闭搜索" else "清除搜索"
        for (i in FindScope.entries.indices) {
            val tab = tabs.getChildAt(i) as android.widget.Button
            val chosen = FindScope.entries[i] == scope
            tab.isSelected = chosen
            tab.setTextColor(if (chosen) Pine else Faded)
            tab.background = if (chosen) surface(Mist, 20) else listFeedback(20)
        }
        fun display(hits: List<FindTarget>, error: String? = null) {
            if (!valid() || !session.accept(query, vaultId, hits)) return
            waitingFor = null
            input.removeCallbacks(loading)
            status.visibility = View.GONE
            if (activateOnArrival === query && error == null && hits.isNotEmpty()) {
                activateOnArrival = null
                choose(session.rows.getOrNull(session.selected))
                if (!valid()) return
            }
            state.notifyDataSetChanged()
            if (error != null || state.count == 0) {
                status.text = error ?: "没有匹配的笔记"
                status.setTextColor(if (error == null) Faded else Danger)
                status.visibility = View.VISIBLE
            }
        }
        val lookup = Runnable {
            if (valid()) worker({
                if (session.pending(query) && active()) query.load(::invokeCore) else emptyList()
            }, { display(emptyList(), it) }) { display(it) }
        }
        input.postDelayed(loading, 400L)
        pending = lookup
        input.postDelayed(lookup, if (query.text.isEmpty()) 0L else 160L)
    }
    panel.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
        override fun onViewAttachedToWindow(v: View) = Unit
        override fun onViewDetachedFromWindow(v: View) {
            pending?.let(input::removeCallbacks)
            input.removeCallbacks(loading)
            session.close()
        }
    })
    panel.viewTreeObserver.addOnWindowFocusChangeListener { if (!it) dialog.dismiss() }
    for (item in FindScope.entries) {
        tabs.add(button(item.label) {
            if (scope != item) {
                scope = item
                refresh()
            }
        }.apply { elevation = 0f })
    }
    clear.setOnClickListener { if (input.text.isEmpty()) dialog.dismiss() else input.text.clear() }
    list.setOnItemClickListener { _, view, index, _ ->
        val entry = session.rows.getOrNull(index)
        if (entry === state.bound(view)) choose(entry)
    }
    input.setOnKeyListener { _, code, event ->
        if (event.action != KeyEvent.ACTION_DOWN || BaseInputConnection.getComposingSpanStart(input.text) >= 0) false
        else when (code) {
            KeyEvent.KEYCODE_ESCAPE -> { dialog.dismiss(); true }
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN -> {
                session.move(if (code == KeyEvent.KEYCODE_DPAD_UP) -1 else 1)
                state.notifyDataSetChanged()
                if (session.selected >= 0) list.smoothScrollToPosition(session.selected)
                true
            }
            else -> false
        }
    }
    input.setOnEditorActionListener { _, action, event ->
        if (action == EditorInfo.IME_ACTION_SEARCH || event?.keyCode == KeyEvent.KEYCODE_ENTER) {
            if (event == null || event.action == KeyEvent.ACTION_DOWN) {
                if (waitingFor != null && input.text.isNotBlank()) activateOnArrival = waitingFor
                else choose(session.rows.getOrNull(session.selected))
            }
            true
        } else false
    }
    input.addTextChangedListener(object : TextWatcher {
        override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
        override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
        override fun afterTextChanged(s: Editable?) = refresh()
    })
    panel.enterMotion(writing = false)
    refresh()
    input.requestFocus()
    input.post {
        if (valid()) getSystemService(InputMethodManager::class.java)?.showSoftInput(input, InputMethodManager.SHOW_IMPLICIT)
    }
}
