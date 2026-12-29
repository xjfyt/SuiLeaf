package app.suileaf

import android.app.AlertDialog
import android.content.res.ColorStateList
import android.graphics.Outline
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.text.TextWatcher
import android.text.method.LinkMovementMethod
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewOutlineProvider
import android.view.ViewTreeObserver
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.PopupMenu
import android.widget.ScrollView
import org.json.JSONArray
import org.json.JSONObject

/** The last committed value survives a lock occurring in the middle of Pinyin composition. */
internal class JournalInput(host: MainActivity, initial: String, heading: Boolean) : EditText(host) {
    var changed: () -> Unit = {}
    var moved: (() -> Unit)? = null

    override fun onSelectionChanged(selStart: Int, selEnd: Int) {
        super.onSelectionChanged(selStart, selEnd)
        moved?.invoke()
    }

    var committed = initial
        private set
    private var preparing = false
    val composing get() = preparing || BaseInputConnection.getComposingSpanStart(text) >= 0

    init {
        isSaveEnabled = false
        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
        importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO
        background = null
        setPadding(host.dp(7), host.dp(6), host.dp(7), host.dp(6))
        setTextColor(Ink)
        setHintTextColor(Faded)
        highlightColor = tint(Pine, 50)
        textSize = if (heading) 26f else 17f
        isAccessibilityHeading = heading
        gravity = Gravity.START or Gravity.TOP
        inputType = InputType.TYPE_CLASS_TEXT or if (heading) 0 else InputType.TYPE_TEXT_FLAG_MULTI_LINE
        if (heading) {
            setSingleLine(true)
            setTypeface(typeface, Typeface.BOLD)
        } else setLineSpacing(host.dp(5).toFloat(), 1.16f)
        imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or
            (if (heading) EditorInfo.IME_ACTION_NEXT else EditorInfo.IME_ACTION_NONE)
        setText(initial)
        addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) { updateCommitted() }
        })
    }

    // TextView 在长按选词前会探测普通上下文菜单，不能让鼠标菜单抢走该手势。
    var selectingByTouch = false
        private set

    override fun performLongClick(): Boolean {
        selectingByTouch = true
        return try { super.performLongClick() } finally { selectingByTouch = false }
    }

    fun updateCommitted() {
        if (composing || committed.contentEquals(text)) return
        committed = text.toString()
        changed()
    }

    override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
        val input = super.onCreateInputConnection(info) ?: return null
        return object : InputConnectionWrapper(input, false) {
            override fun setComposingText(value: CharSequence?, cursor: Int): Boolean {
                preparing = true
                return try { super.setComposingText(value, cursor) } finally { preparing = false }
            }
            override fun finishComposingText(): Boolean =
                super.finishComposingText().also { updateCommitted() }

            override fun commitText(value: CharSequence?, cursor: Int): Boolean =
                super.commitText(value, cursor).also { updateCommitted() }
        }
    }
}

/** Restore after layout, clamping to a possibly larger viewport after a rotation. */
private fun View.whenMeasured(action: () -> Unit) {
    viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
        override fun onPreDraw(): Boolean {
            viewTreeObserver.removeOnPreDrawListener(this)
            action()
            return true
        }
    })
}

internal fun MainActivity.renderEditor(
    note: JSONObject, password: String?, placement: DraftPlacement?, focusDraft: Boolean,
) {
    val pageCurrent = activeCheck()
    val privateNote = password != null || note.optBoolean("locked")
    val day = note.str("date")
    val initialTitle = note.str("title")
    val defaultDate = day.isNotBlank() && (initialTitle == day || placement.isDiary)
    val heading = JournalInput(this, if (defaultDate) "" else initialTitle, true).apply {
        hint = if (defaultDate) localizedNoteDay(day) else "未命名文档"
    }
    val body = JournalInput(this, note.str("body"), false).apply { hint = "写下此刻的想法…" }
    var suggestions: LinkSuggestions? = null
    val tables = if (privateNote) null else TableComponents(this) { body.committed }
    val status = text(if (note.has("rev")) "已保存到本机" else "输入后自动保存", 12, Faded).apply {
        gravity = Gravity.START
        includeFontPadding = false
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
    }
    val preview = text("", 17).apply {
        isSaveEnabled = false
        setTextIsSelectable(true)
        setPadding(dp(7), dp(6), dp(7), dp(6))
        setLineSpacing(dp(5).toFloat(), 1.16f)
    }
    val previewPane = ScrollView(this).apply { addView(preview); visibility = View.GONE }
    val toolbar = row()
    // Clip the entire scrolling strip to one capsule. The border and shadow stay
    // fixed as its individual controls move beneath the rounded ends.
    val tools = HorizontalScrollView(this).apply {
        background = glass(radius = 28)
        setPadding(dp(4), dp(3), dp(4), dp(3))
        elevation = dp(3).toFloat()
        outlineProvider = object : ViewOutlineProvider() {
            override fun getOutline(view: View, outline: Outline) {
                outline.setRoundRect(0, 0, view.width, view.height, view.height / 2f)
                outline.alpha = 0.38f
            }
        }
        clipToOutline = true
        isHorizontalScrollBarEnabled = false
        isHorizontalFadingEdgeEnabled = true
        setFadingEdgeLength(dp(12))
        addView(toolbar)
    }
    val tags = note.optJSONArray("tags")?.let { array ->
        MutableList(array.length()) { i -> array.optString(i) }
    } ?: mutableListOf()
    var favorite = note.optBoolean("favorite")
    val base = noteData(note)
    val locationLabel = text(day.ifEmpty { if (privateNote) "私密笔记" else "笔记" }, 15, Ink, true)
    var id = note.str("id").takeIf { it.isNotBlank() }
    var rev = note.str("rev").takeIf { it.isNotBlank() }
    val excluded = privateNote || note.optBoolean("conflict") || note.optBoolean("deleted")
    val position = readingHistory.visit(vaultId, id.orEmpty(), rev.orEmpty(), excluded)?.safeFor(body.committed)
    fun capturePosition() {
        if (excluded) return
        val reading = previewPane.visibility == View.VISIBLE
        readingHistory.capture(vaultId, id.orEmpty(), rev.orEmpty(), ReadingPosition(
            body.selectionStart, body.selectionEnd, if (reading) previewPane.scrollY else body.scrollY, reading
        ))
    }
    fun rememberCurrent() {
        if (!privateNote && rev != null && !note.optBoolean("conflict") && !note.optBoolean("deleted")) {
            id?.let { rememberNote(it) }
        }
    }
    val writes = DocumentWrites(note, placement)
    val pending = Handler(Looper.getMainLooper())
    var serial = 0L
    var acknowledged = 0L
    var waiting = false
    var failure = false
    var busy = false

    fun canEdit(): Boolean {
        if (!pageCurrent()) return false
        if (busy) { toast("请等待当前操作结束"); return false }
        if (heading.composing || body.composing) { toast("请先确认输入法候选词"); return false }
        return true
    }

    fun snapshot(): JSONObject = JSONObject(base.toString())
        .put("body", body.committed)
        .put("title", if (defaultDate && heading.committed.isBlank()) day else heading.committed)
        .put("tags", JSONArray(tags)).put("favorite", favorite)

    fun persist(at: Long, data: JSONObject) = writes.persist(at, data, password, ::invokeCore)

    fun flush(finish: (() -> Unit)? = null) {
        if (!pageCurrent()) return
        if (busy) { toast("请等待当前操作结束"); return }
        if (finish != null && !canEdit()) return
        if (serial == acknowledged) { finish?.invoke(); return }
        if (waiting && finish == null) return
        val at = serial
        val data = snapshot()
        waiting = true
        status.text = "正在保存…"
        status.setTextColor(Pine)
        worker({ persist(at, data) }, { message ->
            waiting = false
            failure = true
            status.text = "未保存 · 点此重试或另存"
            status.setTextColor(Danger)
            if (finish != null) toast(message)
        }) { result ->
            waiting = false
            failure = false
            val firstSave = id == null
            id = result.getString("id")
            rev = result.getString("rev")
            if (base.str("parentId") != result.str("parentId") && placement.isDiary) {
                parentTrail(locationLabel, result.str("parentId"), result.str("path"))
            }
            adoptPlacement(base, result)
            acknowledged = at
            if (!result.optBoolean("locked", true)) {
                rememberCurrent()
                if (firstSave && !excluded) {
                    readingHistory.visit(vaultId, id.orEmpty(), rev.orEmpty())
                    onHistoryChange?.invoke()
                }
                suggestions?.schedule()
            }
            savedLocally()
            if (at == serial) {
                status.text = "已保存到本机"
                status.setTextColor(Faded)
                if (finish != null && canEdit()) finish()
            } else flush(finish)
        }
    }

    val saveTask = Runnable { flush() }
    fun markChanged() {
        if (!pageCurrent()) return
        // IMEs may commit text without dispatching an Activity touch or key event.
        onUserInteraction()
        serial++
        if (!failure) status.text = "有未保存的修改"
        pending.removeCallbacks(saveTask)
        pending.postDelayed(saveTask, 750)
    }
    body.changed = {
        markChanged()
        tables?.schedule()
        suggestions?.schedule()
    }
    heading.changed = ::markChanged

    onLeave = { done ->
        pending.removeCallbacks(saveTask)
        flush {
            capturePosition()
            done()
        }
    }
    onFind = {
        flush { openQuickFind(if (privateNote) "" else base.str("path")) }
    }
    onRepaint = {
        if (!busy && !heading.composing && !body.composing && canEdit()) {
            flush {
                val current = snapshot().put("id", id).put("rev", rev).put("locked", privateNote)
                goEditor(current, password, placement.takeIf { id == null })
            }
        }
    }
    onHide = {
        heading.changed = {}
        body.changed = {}
        body.moved = null
        suggestions?.hide()
        pending.removeCallbacks(saveTask)
        val vault = vaultId
        val at = serial
        if (at != acknowledged) {
            val data = snapshot()
            saveOnHide {
                try { persist(at, data) }
                catch (error: Exception) {
                    rememberEdit(vault, writes.cursor.id, data, password)
                    throw error
                }
            }
        }
    }

    fun suspendEditing(value: Boolean) {
        busy = value
        heading.isEnabled = !value && body.visibility == View.VISIBLE
        body.isEnabled = !value
    }

    status.setOnClickListener {
        if (!canEdit()) return@setOnClickListener
        if (!failure) { flush(); return@setOnClickListener }
        showDialog(AlertDialog.Builder(this).setTitle("未能保存")
            .setMessage("如其他设备已修改这篇笔记，可将当前编辑另存为副本，保留原版本。")
            .setNegativeButton("继续编辑", null)
            .setNeutralButton("重试") { _, _ -> flush() }
            .setPositiveButton("另存副本") { _, _ ->
                pending.removeCallbacks(saveTask)
                suspendEditing(true)
                val copy = detachedCopy(snapshot(), "副本 · ")
                worker({
                    writes.cursor.id?.let { source ->
                        // An intervening protection change must not become a plain-text copy.
                        invokeCore(json("op" to "get", "id" to source, "password" to password))
                    }
                    invokeCore(json("op" to "save", "kind" to "note", "data" to copy,
                        "password" to password)).also { writes.markCopied() }
                }, { suspendEditing(false); toast(it) }) {
                    suspendEditing(false)
                    acknowledged = serial
                    goEditor(it, password)
                }
            })
    }

    fun editTags() {
        val input = field("用逗号分隔多个标签", tags.joinToString("，"))
        showDialog(AlertDialog.Builder(this).setTitle("笔记标签").setIcon(lineIcon("tag"))
            .setView(column(18).apply { add(input) })
            .setNegativeButton("取消", null).setPositiveButton("保留") { _, _ ->
                val values = input.text.toString().split(',', '，').map { it.trim() }
                    .filter { it.isNotEmpty() }.distinct()
                if (values != tags) {
                    tags.clear()
                    tags.addAll(values)
                    markChanged()
                }
            })
    }

    fun openActions() {
        if (!canEdit()) return
        val choices = mutableListOf("编辑标签", if (favorite) "移出收藏" else "加入收藏",
            if (privateNote) "更改或解除密码" else "设置单篇密码", "历史版本", "移入回收站", setupLabel, "搜索笔记")
        if (!excluded && (id != null || serial > 0)) {
            choices.add("新建子文档")
            choices.add("日记模板")
        }
        showDialog(AlertDialog.Builder(this).setTitle("笔记操作").setIcon(lineIcon("note"))
            .setItems(choices.toTypedArray()) { _, index ->
                when (index) {
                    0 -> editTags()
                    1 -> { favorite = !favorite; markChanged(); toast(if (favorite) "已加入收藏" else "已移出收藏") }
                    5 -> goSettings()
                    6 -> onFind?.invoke()
                    7 -> flush {
                        newChild(json("kind" to "note", "id" to id, "rev" to rev))
                    }
                    8 -> flush {
                        editDailyTemplate(DailyTemplate(id.orEmpty(), rev.orEmpty(), snapshot().str("title")))
                    }
                    else -> flush {
                        val currentId = id
                        val currentRev = rev
                        if (currentId == null || currentRev == null) toast("请先写下内容")
                        else noteAction(index, currentId, currentRev, password,
                            index == 2 && refersToTable(body.committed), ::suspendEditing)
                    }
                }
            })
    }

    fun applyPatch(patch: MarkdownEdit) {
        body.requestFocus()
        body.beginBatchEdit()
        try {
            body.text.replace(patch.start, patch.end, patch.replacement)
            body.setSelection(patch.selectionStart, patch.selectionEnd)
        } finally { body.endBatchEdit() }
    }

    if (!excluded) {
        val links = LinkSuggestions(this, body, {
            LinkPrompt.at(body.committed, body.selectionStart, body.selectionEnd, serial)?.let { prompt ->
                LinkOrigin(vaultId, id.orEmpty(), rev.orEmpty(), day, today(), prompt)
            }
        }, { done -> if (canEdit()) flush(done) }, ::applyPatch)
        suggestions = links
        body.moved = links::schedule
        body.setOnFocusChangeListener { _, focused -> if (focused) links.schedule() else links.hide() }
    }

    fun insert(prefix: String, block: Boolean = false) {
        if (!canEdit()) return
        applyPatch(markdownEdit(body.text, body.selectionStart, body.selectionEnd, prefix, block = block))
    }

    fun applyFormat(target: EditorTarget, format: EditorFormat) {
        if (!body.isShown || !body.isEnabled || !canEdit()) return
        if (format == EditorFormat.TABLE)
            return tableTools(body, target, { serial }, ::canEdit, privateNote, ::applyPatch)
        target.edit(body.text, serial, format)?.let(::applyPatch)
    }
    installWritingMenus(body, { serial }, ::canEdit, ::applyFormat)

    fun formatHere(format: EditorFormat) {
        val anchor = body.selectionStart.coerceAtLeast(0)
        val caret = body.selectionEnd.coerceAtLeast(0)
        applyFormat(EditorTarget(anchor, caret, serial), format)
    }

    val formats = EditorFormat.entries.map { command -> command.title to { formatHere(command) } }
    val items = buildList<Pair<String, () -> Unit>> {
        add("选择日记日期" to { showDateComponent() })
        add("插入笔记引用" to { insertNoteReference { insert(it) } })
        addAll(formats)
    }
    fun tool(control: View) {
        control.background = RippleDrawable(
            ColorStateList.valueOf(Pine).withAlpha(37),
            null, surface(White, 24)
        )
        control.elevation = 0f
        toolbar.add(control)
    }
    fun divider() {
        val stroke = View(this).apply { setBackgroundColor(Border) }
        toolbar.gap(4)
        toolbar.addView(stroke, dp(1), dp(18))
        toolbar.gap(4)
    }
    lateinit var slash: View
    slash = iconButton("plus", "插入组件或 Markdown") {
        if (canEdit()) PopupMenu(this, slash).apply {
            items.forEachIndexed { i, item -> menu.add(0, i, i, item.first) }
            setOnMenuItemClickListener { items[it.itemId].second(); true }
        }.show()
    }
    fun references() {
        if (!canEdit()) return
        flush {
            val saved = rev
            val at = serial
            openReferences(note, body.committed, excluded, id, saved) {
                pageCurrent() && rev == saved && at == serial
            }
        }
    }
    val historyControls = mutableListOf<Pair<View, Boolean>>()
    fun historyButtons() = listOf(false, true).map { forward ->
        val button = iconButton(if (forward) "right" else "left",
            if (forward) "前进到下一篇笔记" else "后退到上一篇笔记") { travel(forward) }
        historyControls.add(button to forward)
        button
    }
    tool(slash)
    tool(iconButton("table", "插入或编辑表格") { formatHere(EditorFormat.TABLE) })
    tool(iconButton("link", if (privateNote) "本文引用" else "双向链接", action = ::references))
    historyButtons().forEach(::tool)
    divider()
    fun undo(command: Int) {
        if (!canEdit()) return
        (if (heading.hasFocus()) heading else body).onTextContextMenuItem(command)
    }
    tool(iconButton("undo", "撤销") { undo(android.R.id.undo) })
    tool(iconButton("redo", "重做") { undo(android.R.id.redo) })
    divider()
    tool(iconButton("image", "插入本地图片") {
        if (canEdit()) flush {
            attachImage(password, ::suspendEditing) { assetId -> insert("![图片](asset://$assetId)", block = true) }
        }
    })
    divider()
    formats.take(7).forEach { tool(button(it.first, action = it.second)) }

    val footer = row().apply {
        gravity = Gravity.CENTER
        clipChildren = false
        setPadding(0, dp(8), 0, dp(4))
    }
    val pictures = iconButton("image", "查看本地图片") {
        showLocalPictures(body.committed, password)
    }
    pictures.visibility = View.GONE
    val links = row().apply {
        historyButtons().forEach { add(it) }
        add(iconButton("link", if (privateNote) "本文引用" else "双向链接", action = ::references))
        visibility = View.GONE
    }
    onHistoryChange = {
        for ((button, forward) in historyControls) {
            val enabled = if (forward) readingHistory.canForward else readingHistory.canBack
            button.visibility = if (enabled) View.VISIBLE else View.GONE
        }
    }
    onHistoryChange?.invoke()
    var previewOffset = position?.takeIf { it.preview }?.scrollY ?: 0
    val save = button("保存", true) { flush() }
    val toggle = button("预览") {}
    toggle.setOnClickListener {
        if (!canEdit()) return@setOnClickListener
        val read = body.visibility == View.VISIBLE
        if (read) {
            suggestions?.hide()
            val source = body.committed
            val density = resources.displayMetrics.density
            val epoch = serial
            preview.text = "正在排版…"
            worker({
                val chunk = source.take(180_000)
                val rendered = markdownPreview(chunk, density)
                json("content" to rendered)
            }, { if (previewPane.visibility == View.VISIBLE) preview.text = "预览未完成，原文仍可编辑。" }) {
                if (epoch == serial && previewPane.visibility == View.VISIBLE) {
                    val rendered = it.get("content") as CharSequence
                    bindPreviewLinks(rendered) { target ->
                        if (pageCurrent() && epoch == serial && previewPane.isShown)
                            openLocalLink(target, note, privateNote)
                    }
                    preview.movementMethod = LinkMovementMethod.getInstance()
                    preview.text = rendered
                    if (previewOffset > 0) previewPane.whenMeasured {
                        if (pageCurrent() && previewPane.isShown) previewPane.scrollTo(0, previewOffset)
                        previewOffset = 0
                    }
                    if (source.length > 180_000) preview.append("\n\n预览仅显示开头部分，完整原文请切换到编辑。")
                }
            }
            getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(body.windowToken, 0)
            previewPane.scrollTo(0, 0)
        } else preview.text = ""
        toggle.text = if (read) "编辑" else "预览"
        save.visibility = if (read) View.GONE else View.VISIBLE
        body.visibility = if (read) View.GONE else View.VISIBLE
        tools.visibility = body.visibility
        previewPane.visibility = if (read) View.VISIBLE else View.GONE
        pictures.visibility = if (read && "asset://" in body.committed) View.VISIBLE else View.GONE
        links.visibility = if (read) View.VISIBLE else View.GONE
        heading.isEnabled = !read
        if (!read) body.requestFocus()
    }

    val root = column().apply {
        setPadding(dp(14), dp(10), dp(14), dp(6))
        clipToPadding = false
        background = GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM,
            intArrayOf(Paper, White, White, White, White, Paper))
    }
    val top = row().apply { clipChildren = false }
    top.add(iconButton("folder", "打开笔记目录") { openDirectory() })
    top.gap(8)
    val info = column().apply {
        gravity = Gravity.CENTER_VERTICAL
        minimumHeight = dp(46)
        add(locationLabel.apply {
            includeFontPadding = false
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            if (privateNote) {
                setCompoundDrawablesRelative(lineIcon("lock", 15, Pine), null, null, null)
                compoundDrawablePadding = dp(4)
            }
            isAccessibilityHeading = true
        })
        gap(3)
        add(status)
        setOnClickListener { status.performClick() }
    }
    top.add(info, 1f)
    top.gap(5)
    top.add(toggle)
    top.gap(8)
    top.add(iconButton("more", "更多笔记操作") { openActions() })
    top.gap(7)
    top.add(iconButton("plus", "新建笔记") { newNote() })
    root.add(top)
    root.gap(9)
    val icon = text("", 25).apply {
        gravity = Gravity.CENTER
        background = listFeedback(21)
        isSaveEnabled = false
    }
    fun renderIcon() {
        val glyph = noteIcon(base)
        icon.text = glyph
        val fallback = if (day.isNotBlank()) "calendar" else "note"
        val placeholder = if (glyph.isEmpty()) lineIcon(fallback, 23, Faded) else null
        icon.setCompoundDrawablesRelative(placeholder, null, null, null)
        icon.setPaddingRelative(if (glyph.isEmpty()) dp(10) else 0, 0, 0, 0)
        icon.contentDescription = if (glyph.isEmpty()) "选择文档图标" else "更换文档图标 $glyph"
    }
    renderIcon()
    icon.setOnClickListener {
        if (!canEdit() || !heading.isEnabled) return@setOnClickListener
        pickNoteIcon(noteIcon(base)) { chosen ->
            if (canEdit() && chosen != base.str("icon")) {
                base.put("icon", chosen)
                renderIcon()
                markChanged()
            }
        }
    }
    root.add(row().apply {
        addView(icon, dp(44), dp(48))
        add(heading, 1f)
    })
    tables?.let { root.add(it.view) }
    root.add(body, 1f)
    root.add(previewPane, 1f)
    suggestions?.let { root.add(it.view) }
    footer.add(tools, 1f)
    footer.add(pictures)
    footer.add(links)
    if (day.isNotBlank()) {
        footer.gap(7)
        footer.add(iconButton("receipt", "记一笔") {
            flush {
                if (password != null && id == null) toast("请先保存私密日记")
                else if (password != null) {
                    showDialog(AlertDialog.Builder(this).setTitle("创建独立加锁账目？")
                        .setMessage("这笔记录将随日记一起加锁，普通收支汇总不会包含它。")
                        .setNegativeButton("取消", null)
                        .setPositiveButton("记一笔") { _, _ -> editExpense(day, id, password) })
                } else editExpense(day, id)
            }
        })
    }
    footer.gap(7)
    footer.add(save)
    root.add(footer)
    heading.setOnEditorActionListener { _, action, event ->
        val enter = event?.keyCode == KeyEvent.KEYCODE_ENTER
        when {
            heading.composing -> false
            enter && event?.action == KeyEvent.ACTION_DOWN -> true
            enter || action == EditorInfo.IME_ACTION_NEXT || action == EditorInfo.IME_ACTION_DONE ->
                body.requestFocus()
            else -> false
        }
    }
    replaceContent(root)
    val origin = placement as? DraftPlacement.Child
    parentTrail(locationLabel, origin?.parentId ?: note.str("parentId"),
        if (origin == null) note.str("path") else null, origin?.revision)
    if (position != null) {
        body.setSelection(position.start, position.end)
        if (position.preview) toggle.performClick()
        else body.whenMeasured {
            if (pageCurrent() && body.isShown && serial == 0L) {
                val viewport = body.height - body.compoundPaddingTop - body.compoundPaddingBottom
                val limit = ((body.layout?.height ?: 0) - viewport).coerceAtLeast(0)
                body.scrollTo(0, position.scrollY.coerceAtMost(limit))
            }
        }
    }
    if (focusDraft && id == null) {
        val target = if (placement.isDiary) body else heading
        target.requestFocus()
        target.post {
            if (pageCurrent() && target.isAttachedToWindow && target.hasFocus()) {
                getSystemService(InputMethodManager::class.java)?.showSoftInput(target, InputMethodManager.SHOW_IMPLICIT)
            }
        }
    }
    rememberCurrent()
    tables?.update()
}
